// Read local DeepSeek-account usage on demand. No networking, no prompt or path
// in the result. Each compressed v4 record is a separate Zstandard frame.
import { readFileSync, readdirSync, lstatSync } from 'node:fs'
import { join, resolve, isAbsolute } from 'node:path'
import { homedir } from 'node:os'
import { pathToFileURL } from 'node:url'
import { zstdDecompressSync } from 'node:zlib'

const limit = {
  files: 450,
  compressed: 96 * 1024 * 1024,
  uncompressed: 384 * 1024 * 1024,
  frames: 65000,
}
const validInt = (x) => Number.isSafeInteger(x) && x >= 0 && x <= 1e10
function empty(model = '', effort = '') {
  return {
    model,
    effort,
    requests: 0,
    input: 0,
    cache_read: 0,
    cache_write: 0,
    output: 0,
    reasoning: 0,
    total: 0,
  }
}
function realDir(p) {
  try {
    return lstatSync(p).isDirectory()
  } catch {
    return false
  }
}
export function localRoots(home = homedir(), extra = process.env.QUOTA_TRIO_DSH_SESSIONS) {
  const personal = join(home, '.dsh')
  const sessions = join(personal, 'sessions')
  const roots = realDir(personal) && realDir(sessions) ? [sessions] : []
  if (
    extra &&
    isAbsolute(extra) &&
    !extra.startsWith('\\\\') &&
    realDir(extra) &&
    !roots.includes(extra)
  )
    roots.push(extra)
  return roots
}
export function scan(kind, roots = localRoots(), now = Date.now()) {
  if (!['weekly', 'five-hour'].includes(kind)) throw Error('window')
  const start = now - (kind === 'weekly' ? 168 : 5) * 3600000
  let partial = false,
    files = 0,
    compressed = 0,
    expanded = 0,
    frames = 0
  const seen = new Set(),
    rows = new Map(),
    total = empty('total')
  function add(record, config, session) {
    const t = record.time,
      item = record.data,
      u = item?.usage,
      m = item?.message
    if (!u || !Number.isSafeInteger(t) || t < start || t > now) return
    const provider = m?.source?.provider ?? config?.provider
    const model = m?.source?.model ?? config?.model
    if (provider !== 'deepseek-account') return
    if (!/^deepseek-[a-zA-Z0-9._-]{1,52}$/.test(model || '')) {
      partial = true
      return
    }
    const effort = /^(?:low|medium|high|xhigh|max|off|minimal)$/.test(config?.reasoningEffort)
      ? config.reasoningEffort
      : 'default'
    const fields = [u.inputTokens, u.cacheReadTokens ?? 0, u.cacheWriteTokens ?? 0, u.outputTokens]
    if (!fields.every(validInt)) {
      partial = true
      return
    }
    const [input, cr, cw, output] = fields
    const n = input + cr + cw + output
    if (n === 0) return
    if (u.totalTokens !== undefined && u.totalTokens !== n) {
      partial = true
      return
    }
    const key =
      typeof m?.id === 'string' && m.id.length > 0 && m.id.length <= 240
        ? 'message:' + m.id
        : session && Number.isSafeInteger(record.seq)
          ? 'seq:' + session + ':' + record.seq
          : null
    if (!key) {
      partial = true
      return
    }
    if (seen.has(key)) return
    seen.add(key)
    const group = model + ' ' + effort
    if (!rows.has(group)) rows.set(group, empty(model, effort))
    for (const r of [rows.get(group), total]) {
      r.requests++
      r.input += input
      r.output += output
      r.cache_read += cr
      r.cache_write += cw
      r.total += n
    }
  }
  const candidates = []
  function visit(folder, depth) {
    if (depth > 3 || !realDir(folder)) return
    try {
      for (const entry of readdirSync(folder, { withFileTypes: true })) {
        if (entry.isSymbolicLink()) continue
        const path = join(folder, entry.name)
        if (entry.isDirectory()) visit(path, depth + 1)
        if (!entry.isFile() || !/^session\.v\d+\.jsonl\.zstd$/.test(entry.name)) continue
        const st = lstatSync(path)
        if (!st.isFile() || st.mtimeMs < start) continue
        if (entry.name !== 'session.v4.jsonl.zstd') {
          partial = true
          continue
        }
        candidates.push({ path, mtime: st.mtimeMs, size: st.size })
      }
    } catch {
      partial = true
    }
  }
  for (const root of roots) visit(root, 0)
  for (const f of candidates.sort((a, b) => b.mtime - a.mtime)) {
    if (files >= limit.files || expanded >= limit.uncompressed || frames >= limit.frames) {
      partial = true
      break
    }
    if (compressed + f.size > limit.compressed || f.size > 40 * 1024 * 1024) {
      partial = true
      continue
    }
    compressed += f.size
    let session = '',
      config = {}
    try {
      let buf = readFileSync(f.path)
      files++
      while (buf.length) {
        if (++frames > limit.frames || expanded >= limit.uncompressed) {
          partial = true
          break
        }
        const block = zstdDecompressSync(buf, { info: true, maxOutputLength: 16 * 1024 * 1024 })
        const consumed = block.engine.bytesWritten
        if (!consumed || consumed > buf.length) throw Error('frame')
        buf = buf.subarray(consumed)
        expanded += block.buffer.length
        for (const str of block.buffer.toString('utf8').trim().split('\n')) {
          if (!str) continue
          let rec
          try {
            rec = JSON.parse(str)
          } catch {
            partial = true
            continue
          }
          if (rec.type === 'session') {
            session = String(rec.id ?? '').slice(0, 200)
            config = {}
          }
          if (rec.type === 'request/header') config = rec.data?.header?.config ?? {}
          if (rec.type === 'model/selection') config = rec.data ?? {}
          if (rec.type === 'assistant/message') add(rec, config, session)
        }
      }
    } catch {
      partial = true
    }
  }
  return {
    kind,
    start_ms: start,
    end_ms: now,
    used_percent: null,
    rows: [...rows.values()].sort((a, b) => b.total - a.total),
    total,
    files_scanned: files,
    partial,
    rolling: true,
  }
}
if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  try {
    process.stdout.write('TRIO_USAGE_V1 ' + JSON.stringify(scan(process.argv[2])) + '\n')
  } catch {
    process.exitCode = 2
  }
}
