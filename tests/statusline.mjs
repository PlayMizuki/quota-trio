// Launch the real GUI-subsystem executable with pipes, as Claude Code would.
// Keep this independent of both an installed app and any real user data.
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { tmpdir } from 'node:os'
const exe = resolve(process.argv[2] || 'src-tauri/target/release/quota-trio.exe')
const folder = mkdtempSync(join(tmpdir(), 'trio-smoke-'))
try {
  const sample = {
    session_id: 'private',
    cwd: 'work',
    rate_limits: {
      five_hour: { used_percentage: 12, resets_at: Math.floor(Date.now() / 1000) + 3600 },
      seven_day: { used_percentage: 50, resets_at: Math.floor(Date.now() / 1000) + 36000 },
    },
  }
  function run(body) {
    const proc = spawnSync(exe, ['--claude-statusline'], {
      cwd: folder,
      input: JSON.stringify(body),
      encoding: 'utf8',
      timeout: 6500,
      windowsHide: true,
      env: { ...process.env, QUOTA_TRIO_DATA_DIR: folder },
    })
    assert.equal(proc.error, undefined)
    assert.equal(proc.status, 0)
    return proc.stdout.trim()
  }
  assert.equal(run(sample), 'Claude  5h 88% left  7d 50% left')
  const read = () => JSON.parse(readFileSync(join(folder, 'claude-status.json'), 'utf8'))
  const first = read()
  assert.deepEqual(first.limits, sample.rate_limits)
  assert.deepEqual(Object.keys(first).sort(), ['limits', 'observed_at_ms'])
  assert.equal(run({}), 'Claude')
  assert.deepEqual(read(), first)
  console.log('PASS: native status line, projected JSON, no overwrite on empty input')
} finally {
  rmSync(folder, { recursive: true, force: true })
}
