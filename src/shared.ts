import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import './base.css'

export type Period = 'five-hour' | 'weekly'
export type Bucket = {
  kind: string
  remaining_percent: number | null
  resets_at_ms: number | null
  window_duration_mins: number | null
}
export type Wallet = { currency: 'CNY' | 'USD'; paid: number; granted: number; total: number }
type Snapshot = {
  source: string
  observed_at_ms: number | null
  five_hour: Bucket | null
  long_window: Bucket | null
  extra: Bucket[]
  wallets?: Wallet[]
}
export type Reading = {
  snapshot: Snapshot
  status: string
  next_ms: number
  busy: boolean
  revision: number
}
export type Prefs = {
  theme: string
  language: string
  mini: boolean
  pin: boolean
  motion: boolean
  dock: boolean
  opacity: number
  mode: Period
  intervals: number[]
  codex_five_hour: 'auto' | 'show' | 'hide'
  hide_balance: boolean
}

export const names = ['Codex', 'Claude', 'Gemini', 'DeepSeek']
export const periods: Period[] = ['five-hour', 'weekly']
export const rows: Reading[] = []
export let prefs: Prefs
export const t = (cn: string, en: string) => (prefs?.language === 'en' ? en : cn)
export const label = (period: Period) =>
  period === 'weekly' ? t('每周', 'Weekly') : t('5 小时', '5 hours')
export const el = (selector: string) => document.querySelector<HTMLElement>(selector)!
export const escapeText = (s: string) =>
  s
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
const paths: Record<string, string> = {
  pin: 'M8 3h8l-1 7 3 3v2H6v-2l3-3-1-7ZM12 15v6',
  settings:
    'M3 7h3m5 0h10M3 17h10m5 0h3M11 7a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0Zm7 10a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0Z',
  close: 'M6 6l12 12M6 18 18 6',
  back: 'M19 12H5m7-7-7 7 7 7',
  next: 'M9 5l7 7-7 7',
  sync: 'M20 5v5h-5M4 19v-5h5M4.6 9a8 8 0 0 1 15-1l.4 2M4 14l.4 2a8 8 0 0 0 15-1',
  time: 'M21 12a9 9 0 1 0-18 0 9 9 0 1 0 18 0M12 6.8V12l3.5 2',
  exit: 'M12 2v10M6.5 5.5a8.5 8.5 0 1 0 11 0',
}
export function icon(name: string) {
  return `<svg class="icon ${name}" aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><path d="${paths[name]}"/></svg>`
}
export const brand = '<span class="brand" aria-hidden="true"><i></i><i></i><i></i><i></i></span>'
export function mark(i: number) {
  const symbols = [
    '<path d="M12 1.8 21.3 7v10L12 22.2 2.7 17V7Z" stroke-linejoin="round" stroke-width="2.2" fill="none" stroke="currentColor"/><path d="m7.4 9 3.1 3-3.1 3m5.4 0h3.8" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="2.1"/>',
    Array.from(
      { length: 12 },
      (_, i) =>
        `<path transform="rotate(${i * 30 + 9} 12 12)" d="M10.45 12 10.9 ${i % 3 === 0 ? 2.3 : 1.1}l2.2-.3.45 11.2Z"/>`,
    ).join('') + '<circle cx="12" cy="12" r="2"/>',
    '<path d="M12 0C13.55 7.6 16.4 10.45 24 12c-7.6 1.55-10.45 4.4-12 12C10.45 16.4 7.6 13.55 0 12 7.6 10.45 10.45 7.6 12 0Z"/>',
    '<path fill-rule="evenodd" d="M1.1 12.2c0-3.1 2.5-5.7 5.7-5.7 5.5 0 6 6.7 10.6 5.7a5.9 5.9 0 0 1-1.6-5.7c2.1.1 3.2.9 4.1 2.5 1-1.5 2.4-2.2 4-2.2.1 2.7-1 4.3-3.3 5.2-.7 5.3-4.1 8.3-9.6 8.3-5.3 0-9.9-3.5-9.9-8.1Zm4.7.6a1.15 1.15 0 1 0 0-2.3 1.15 1.15 0 0 0 0 2.3Z"/><path d="M8.2 4.9C9.2 2.5 11 2.2 12.8 3.4c-2 .2-2.7 2-4.6 1.5Z"/>',
  ]
  return `<svg class="mark p${i}" aria-hidden="true" viewBox="0 0 24 24" fill="currentColor">${symbols[i]}</svg>`
}
export function fresh(i: number, now = Date.now()) {
  const { source, observed_at_ms: stamp } = rows[i].snapshot
  if (!stamp || source === 'none') return false
  const max = i === 0 ? (source === 'app-server' ? 120000 : 300000) : i === 3 ? 240000 : 900000
  return stamp - now <= 60000 && now - stamp <= Math.max(max, prefs.intervals[i] * 1000 + 30000)
}
export function bucket(i: number, p: Period) {
  const s = rows[i].snapshot
  return p === 'five-hour' ? s.five_hour : s.long_window?.kind === 'weekly' ? s.long_window : null
}
export function visiblePeriods(i: number): Period[] {
  if (i === 3) return []
  if (i !== 0) return periods
  const show =
    prefs.codex_five_hour === 'show' ||
    (prefs.codex_five_hour === 'auto' && !!rows[0].snapshot.five_hour)
  return show ? periods : ['weekly']
}
export function wallets(): Wallet[] {
  if (
    !fresh(3) ||
    ['not-logged-in', 'authentication-required', 'missing-profile'].includes(rows[3].status)
  )
    return []
  return (rows[3].snapshot.wallets ?? []).filter(
    (w) =>
      ['CNY', 'USD'].includes(w.currency) && [w.total, w.paid, w.granted].every(Number.isFinite),
  )
}
export function money(
  w: Wallet | undefined,
  part: 'total' | 'paid' | 'granted' = 'total',
  compact = false,
) {
  if (prefs.hide_balance) return '•••'
  if (!w) return '—'
  const amount = w[part],
    v = Math.abs(amount),
    sign = (amount < 0 ? '−' : '') + (w.currency === 'CNY' ? '¥' : '$')
  if (v > 0 && v < 0.01) return amount > 0 ? '&lt;' + sign + '0.01' : sign + '0.01'
  if (compact && v >= 10000)
    return (
      sign +
      (v >= 1e9
        ? (v / 1e9).toFixed(1) + 'B'
        : v >= 1e6
          ? (v / 1e6).toFixed(1) + 'M'
          : (v / 1e3).toFixed(1) + 'k')
    )
  const cents = Math.floor(v * 100 + 1e-8) / 100
  return (
    sign +
    cents.toLocaleString(prefs.language, {
      minimumFractionDigits: 2,
      maximumFractionDigits: 2,
      useGrouping: !compact,
    })
  )
}
export const walletText = (w: Wallet | undefined, compact = false) =>
  money(w, 'total', compact).replace('&lt;', '<')
export function remaining(i: number, b: Bucket | null, now = Date.now()) {
  const n = b?.remaining_percent
  return b &&
    fresh(i, now) &&
    (!b.resets_at_ms || b.resets_at_ms > now) &&
    typeof n === 'number' &&
    Number.isFinite(n)
    ? Math.min(100, Math.max(0, n))
    : null
}
export const percent = (n: number | null) =>
  n == null ? '—' : n > 0 && n < 1 ? '<1%' : n > 99 && n < 100 ? '>99%' : Math.round(n) + '%'
export const clock = (ts: number) =>
  new Date(ts).toLocaleTimeString(prefs.language, {
    hour12: false,
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
  })
export const date = (ts: number) =>
  new Date(ts).toLocaleString(prefs.language, {
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hour12: false,
  })
export function countdown(reset: number | null) {
  if (!reset) return t('未定', 'No reset')
  const sec = Math.ceil((reset - Date.now()) / 1000)
  if (sec <= 0) return t('待同步', 'Sync due')
  const d = Math.floor(sec / 86400),
    h = Math.floor((sec % 86400) / 3600),
    m = Math.floor((sec % 3600) / 60)
  const pad = (n: number) => n.toString().padStart(2, '0')
  return d ? `${d}${t('天 ', 'd ')}${pad(h)}h ${pad(m)}m` : `${pad(h)}:${pad(m)}:${pad(sec % 60)}`
}
export function status(i: number) {
  const r = rows[i]
  const states: Record<string, string> = {
    'not-running': t('未启动', 'Offline'),
    'not-logged-in': t('未登录', 'Signed out'),
    'authentication-required': t('需登录', 'Sign in'),
    'rate-limited': t('请求受限', 'Rate limited'),
    disconnected: t('未连接', 'Offline'),
    'network-error': t('网络异常', 'Network error'),
    'missing-profile': t('检查连接', 'Check setup'),
    'wallet-unavailable': t('余额不可用', 'No reading'),
    'waiting-statusline': t('等待状态栏', 'Awaiting data'),
    starting: t('连接中', 'Connecting'),
    error: t('暂时不可用', 'Unavailable'),
  }
  if (r.snapshot.source === 'session' && fresh(i)) return t('本机记录', 'Local log')
  if (r.status !== 'connected') return states[r.status] || t('未连接', 'Offline')
  if (!fresh(i)) return t('已过期', 'Stale')
  if (r.snapshot.source === 'statusline') return t('状态栏', 'Status line')
  return t('实时', 'Live')
}
export const change = (key: keyof Prefs, value: Prefs[keyof Prefs]) =>
  invoke<Prefs>('update', { key, value })
export async function connect(render: () => void) {
  let prefsRevision = 0
  function paint() {
    if (!prefs || rows.filter(Boolean).length !== names.length) return
    const root = document.documentElement
    root.lang = prefs.language
    root.dataset.theme = prefs.theme
    root.dataset.motion = String(prefs.motion)
    root.style.setProperty('--opacity', String(prefs.opacity / 100))
    render()
  }
  await listen<[number, Reading]>('reading', ({ payload: [index, row] }) => {
    if ((rows[index]?.revision ?? -1) < row.revision) {
      rows[index] = row
      paint()
    }
  })
  await listen<Prefs>('prefs', (event) => {
    prefsRevision++
    prefs = event.payload
    paint()
  })
  const [p, initial] = await invoke<[Prefs, Reading[]]>('initial')
  if (!prefsRevision) prefs = p
  initial.forEach((v, i) => {
    if ((rows[i]?.revision ?? -1) <= v.revision) rows[i] = v
  })
  paint()
}
