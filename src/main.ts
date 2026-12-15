import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { enable, disable, isEnabled } from '@tauri-apps/plugin-autostart'
import {
  connect,
  el,
  t,
  rows,
  prefs,
  periods,
  label,
  mark,
  remaining,
  percent,
  bucket,
  names,
  status,
  change,
  clock,
  date,
  countdown,
  brand,
  icon,
  escapeText,
  fresh,
  type Period,
  type Bucket,
  type Prefs,
} from './shared'
import { renderUsage, type UsageReport } from './usage'
import { visiblePeriods, wallets, money, type Wallet } from './shared'
import './style.css'

const panel = el('#panel'),
  body = el('#body'),
  head = el('header'),
  foot = el('footer')
const win = getCurrentWindow()
let page = 'home',
  current = 0,
  kind: Period = 'five-hour',
  request = 0,
  toastTimer = 0,
  auto: boolean | undefined
let lastKey = '',
  lastRead = '',
  lastSecond = '',
  usageKey = ''
let claudeExample = ''
function toast(msg: string) {
  const node = el('#toast')
  node.textContent = msg
  node.hidden = false
  clearTimeout(toastTimer)
  toastTimer = window.setTimeout(() => (node.hidden = true), 2400)
}
const failed = () => toast(t('操作未完成，请重试', 'Could not apply. Try again.'))
function action(id: string, title: string, on = false) {
  return `<button type="button" class="tool ${on ? 'active' : ''}" data-action="${id}" title="${title}" aria-label="${title}" ${id === 'pin' ? 'aria-pressed="' + on + '"' : ''}>${icon(id)}</button>`
}
function tabs(scope: string, active: Period) {
  const items = scope === 'usage' && current === 0 ? visiblePeriods(0) : periods
  const title = (k: Period) =>
    scope === 'usage' && current === 3
      ? k === 'weekly'
        ? t('近 7 天', 'Last 7d')
        : t('近 5 小时', 'Last 5h')
      : label(k)
  if (items.length === 1)
    return `<span class="muted">${title(items[0])} · ${t('用量明细', 'Usage')}</span>`
  return `<div class="tabs">${items.map((k) => `<button data-${scope}="${k}" aria-pressed="${k === active}">${title(k)}</button>`).join('')}</div>`
}
function bar(n: number | null) {
  return `<span class="track"><i style="width:${n ?? 0}%"></i></span>`
}
function metric(i: number, p: Period) {
  const b = bucket(i, p),
    n = remaining(i, b)
  const reset = b?.resets_at_ms
  const title = reset
    ? t('重置时间 ', 'Resets ') + date(reset)
    : t('暂未提供重置时间', 'No reset scheduled')
  return `<span class="metric ${n == null ? 'empty' : ''} ${n != null && n <= 15 ? 'low' : ''}" title="${title}">
 <span class="line"><strong>${escapeText(percent(n))}</strong><span>${label(p)}</span></span>
 ${bar(n)}
 <span class="count" data-reset="${reset ?? 0}">${icon('time')}<span>${b ? countdown(reset ?? null) : '—'}</span></span></span>`
}
function walletHome() {
  if (prefs.hide_balance)
    return `<span class="wallet-empty muted">•••　${t('余额已隐藏', 'Balance hidden')}</span>`
  const all = wallets(),
    w = all[0]
  if (!w)
    return `<span class="wallet-empty muted">${t('暂时没有余额读数，点击查看详情', 'No wallet reading. Click for details.')}</span>`
  if (all.length > 1)
    return `<span class="currency-list">${all.map((item) => `<span><small>${item.currency}</small><strong>${money(item)}</strong></span>`).join('')}</span>`
  return `<span class="wallet-overview ${w.total <= 0 ? 'low' : ''}">
 <span><small>${t('余额合计', 'Balance')}</small><strong>${money(w)}</strong></span>
 <span><small>${t('充值', 'Paid')}</small><b>${money(w, 'paid')}</b></span>
 <span><small>${t('赠送', 'Granted')}</small><b>${money(w, 'granted')}</b></span>
 </span>`
}
function walletPanel(w: Wallet) {
  const available = Math.max(w.paid, 0) + Math.max(w.granted, 0)
  const ratio = available > 0 ? (Math.max(w.paid, 0) / available) * 100 : 0
  const title = t('金额构成 · 充值与赠送', 'Balance split · paid and granted')
  return `<section class="extra wallet-detail ${w.total <= 0 ? 'low' : ''}">
 <div class="line"><b>${w.currency} · ${t('余额合计', 'Total balance')}</b><strong>${money(w)}</strong></div>
 ${available > 0 && w.granted >= 0 && w.paid >= 0 ? `<span class="track split" title="${title}"><i style="width:${ratio}%"></i></span>` : ''}
 <div class="line split-row"><span>${t('充值余额', 'Paid balance')}</span><b>${money(w, 'paid')}</b></div>
 <div class="line split-row gift"><span>${t('赠送余额', 'Granted balance')}</span><b>${money(w, 'granted')}</b></div></section>`
}
function card(i: number) {
  const r = rows[i],
    s = r.snapshot
  const live = fresh(i) && r.status === 'connected' && s.source !== 'statusline'
  const cached = s.source === 'cache' && fresh(i)
  const time = s.observed_at_ms ? date(s.observed_at_ms) : '—'
  const tag =
    s.source === 'statusline' && fresh(i) && s.observed_at_ms
      ? t('记录于 ', 'As of ') + clock(s.observed_at_ms).slice(0, 5)
      : (cached ? t('缓存 · ', 'Cache · ') : '') + status(i)
  const stamp = live && s.observed_at_ms ? clock(s.observed_at_ms) : tag
  const tagTitle = t('上次获取 ', 'Last reading ') + time
  const title =
    i === 2
      ? 'Gemini <small>Antigravity</small>'
      : i === 3
        ? 'DeepSeek <small>Harness</small>'
        : names[i]
  const show = visiblePeriods(i)
  return `<button class="card p${i}" data-provider="${i}" title="${t('查看详情', 'Details')}">
 <span class="card-head">${mark(i)}<b>${title}</b><span class="status ${live ? 'live' : ''}" title="${tagTitle}">${stamp}</span>${icon('next')}</span>
 ${i === 3 ? walletHome() : `<span class="metrics ${show.length === 1 ? 'single' : ''}">${show.map((p) => metric(i, p)).join('')}</span>`}</button>`
}
function extra(i: number, b: Bucket) {
  const map: Record<string, string> = {
    'weekly-opus': 'Opus · ' + label('weekly'),
    'weekly-sonnet': 'Sonnet · ' + label('weekly'),
    'long-window': t('长周期', 'Long period'),
  }
  const n = remaining(i, b)
  return `<section class="extra"><div class="line"><b>${escapeText(map[b.kind] ?? b.kind)}</b><strong>${escapeText(percent(n))}</strong></div>${bar(n)}<div class="muted">${b.resets_at_ms ? t('重置于 ', 'Resets ') + date(b.resets_at_ms) : t('暂未提供重置时间', 'No reset scheduled')}</div></section>`
}
function detail(i: number) {
  const r = rows[i],
    s = r.snapshot
  const source =
    s.source === 'cache'
      ? t('缓存', 'Cache')
      : s.source === 'session'
        ? t('本机日志', 'Local log')
        : ['Codex CLI', 'Claude Code', 'Antigravity', 'DeepSeek Harness'][i]
  const help: Record<string, string> = {
    'not-running':
      i === 3
        ? t('未找到本机的 DeepSeek Harness。', 'DeepSeek Harness was not found.')
        : t('打开 Antigravity 后会自动连接。', 'Open Antigravity to reconnect.'),
    'not-logged-in':
      i === 3
        ? t('请在 DeepSeek Harness 登录后刷新。', 'Sign in to DeepSeek Harness and refresh.')
        : t('请先登录 Claude Code。', 'Sign in to Claude Code.'),
    'missing-profile': t(
      '请检查 Harness 中的 quota-trio-1-3 配置。',
      'Check the quota-trio-1-3 profile in Harness.',
    ),
    'waiting-statusline': t(
      '连接 Claude Code 的状态栏后，收到答复时会更新额度。',
      'Connect Claude Code’s status line. Limits update after a reply.',
    ),
    'wallet-unavailable': t(
      '账号余额暂不可用，请稍后刷新。',
      'Wallet temporarily unavailable. Try again later.',
    ),
    'authentication-required': t('请在原应用中重新登录。', 'Sign in again in the original app.'),
    'rate-limited': t('服务暂时限流，将按指定时间重试。', 'Rate limited. Waiting to retry.'),
    disconnected: t('请确认 Codex 可用且已登录。', 'Check your Codex installation and sign-in.'),
    'network-error': t('请检查网络或原有代理设置。', 'Check your network or proxy.'),
  }
  const extras =
    i === 2
      ? []
      : [...s.extra].sort((a, b) => (a.window_duration_mins ?? 0) - (b.window_duration_mins ?? 0))
  if (i !== 2 && s.long_window && s.long_window.kind !== 'weekly') extras.unshift(s.long_window)
  const primary = visiblePeriods(i)
    .map((p) => {
      const b = bucket(i, p),
        n = remaining(i, b)
      return `<section class="extra"><div class="line"><b>${label(p)} · ${t('剩余', 'Left')}</b><strong>${escapeText(percent(n))}</strong></div>
  ${bar(n)}<div class="line"><span class="muted">${b?.resets_at_ms ? t('重置于 ', 'Resets ') + date(b.resets_at_ms) : t('暂无重置时间', 'No reset scheduled')}</span>
  <button class="link" data-usage="${p}">${t('用量明细', 'Tokens')}${icon('next')}</button></div></section>`
    })
    .join('')
  return `<div class="details ${extras.length > 1 ? 'dense' : ''} p${i}"><section class="meta"><div class="line"><b>${source}</b><span>${status(i)}</span></div>
 <div class="muted">${t('上次获取', 'Last reading')} ${s.observed_at_ms ? date(s.observed_at_ms) : '—'} · ${t('下次', 'Next')} ${r.next_ms ? clock(r.next_ms) : '—'}</div>
 ${help[r.status] ? `<p>${help[r.status]}</p>` : ''}
 ${i === 1 ? `<button class="link" data-action="claude-example">${t('查看状态栏接入方法', 'Connect the status line')}${icon('next')}</button>` : ''}</section>${primary}
 ${
   i === 3
     ? `${prefs.hide_balance ? `<section class="extra"><div class="line"><b>${t('余额已隐藏', 'Balance hidden')}</b><span>•••</span></div></section>` : wallets().map(walletPanel).join('')}
 <section class="extra"><div class="line"><b>${t('本机 Token', 'Local tokens')}</b><button class="link" data-usage="weekly">${t('用量明细', 'Usage details')}${icon('next')}</button></div>
 <p class="muted">${t('按模型和思考强度统计最近 5 小时或 7 天。', 'By model and effort over the last 5 hours or 7 days.')}</p></section>
 <p class="muted">${t('余额来自 Harness 已登录的账号。各币种分别统计，金额构成按充值和赠送区分。', 'From your signed-in Harness account. Currencies are separate. The bar shows the paid and granted split.')}</p>`
     : extras.map((b) => extra(i, b)).join('')
 }
 ${i === 2 ? `<p class="muted">${t('仅显示 Gemini。用量明细按本机记录统计，含缓存读取。', 'Gemini only. Local token counts include cache reads.')}</p>` : ''}</div>`
}
function opt(k: string, v: string, txt: string, sel: string) {
  return `<option value="${v}" ${sel === v ? 'selected' : ''}>${txt}</option>`
}
function settings() {
  const toggle = (key: string, name: string, on: boolean, disabled = false) =>
    `<label>${name}<input type="checkbox" role="switch" data-pref="${key}" ${on ? 'checked' : ''} ${disabled ? 'disabled' : ''}></label>`
  const select = (key: keyof Prefs, title: string, opts: string[][]) =>
    `<label>${title}<select data-pref="${key}">${opts.map(([v, txt]) => opt(key, v, txt, String(prefs[key]))).join('')}</select></label>`
  return `<div class="settings"><section>
 ${select('theme', t('外观', 'Appearance'), [
   ['system', t('跟随系统', 'System')],
   ['light', t('浅色', 'Light')],
   ['dark', t('深色', 'Dark')],
 ])}
 ${select('language', t('语言', 'Language'), [
   ['zh-CN', '简体中文'],
   ['en', 'English'],
 ])}
 ${select('codex_five_hour', t('Codex 5 小时额度', 'Codex 5-hour limit'), [
   ['auto', t('按套餐自动', 'Auto')],
   ['show', t('始终显示', 'Always show')],
   ['hide', t('仅显示每周', 'Weekly only')],
 ])}
 <label>${t('背景不透明度', 'Opacity')}<span class="slider"><input type="range" min="60" max="100" step="5" data-pref="opacity" value="${prefs.opacity}"><output>${prefs.opacity}%</output></span></label>
 ${toggle('mini', t('显示悬浮条', 'Floating bar'), prefs.mini)}
 ${toggle('hide_balance', t('隐藏 DeepSeek 金额', 'Hide DeepSeek amounts'), prefs.hide_balance)}
 ${toggle('dock', t('贴近左右边缘时收起', 'Collapse at screen edge'), prefs.dock, !prefs.mini)}
 ${toggle('motion', t('过渡动画', 'Animations'), prefs.motion)}
 ${toggle('auto', t('开机启动', 'Launch at sign-in'), !!auto, auto === undefined)}
 </section><h3>${t('自动刷新间隔', 'Refresh interval')}</h3><section>${names
   .map((n, i) => {
     const values = [
       ...new Set([
         ...(i === 0 ? [15] : []),
         30,
         60,
         120,
         300,
         600,
         ...(i === 0 ? [] : [900, 1800]),
         prefs.intervals[i],
       ]),
     ].sort((a, b) => a - b)
     return `<label><span>${mark(i)}${n}</span><select data-interval="${i}">${values.map((v) => opt('intervals', String(v), v % 60 === 0 ? v / 60 + t(' 分钟', ' min') : v + t(' 秒', ' sec'), String(prefs.intervals[i]))).join('')}</select></label>`
   })
   .join(
     '',
   )}</section><p class="muted">${t('Codex 只有周额度时，浮条标记 7d。隐藏金额仅影响显示，余额仍在本机更新。', 'A 7d badge marks weekly-only Codex plans. Hidden balances still refresh locally.')}</p></div>`
}
function footer() {
  if (page === 'connect') return '<span class="muted">Claude Code · statusLine</span>'
  if (page === 'settings')
    return `<span class="muted">Quota Trio · 1.3</span><button class="plain" data-action="exit">${icon('exit')}${t('退出程序', 'Quit')}</button>`
  const left =
    page === 'home'
      ? `<span class="switcher">${t('悬浮条', 'Bar')}${tabs('mode', prefs.mode)}</span>`
      : page === 'usage'
        ? tabs('usage', kind)
        : `<span class="muted">${t('每', 'Every ')} ${prefs.intervals[current]} ${t('秒刷新', 'sec')}</span>`
  return `${left}<button class="plain" data-action="refresh">${icon('sync')}${page === 'home' ? t('刷新全部', 'Refresh all') : t('刷新', 'Refresh')}</button>`
}
function layout() {
  const home = page === 'home'
  const title = home
    ? t('剩余额度', 'Quota left')
    : page === 'settings'
      ? t('设置', 'Settings')
      : page === 'connect'
        ? t('连接 Claude Code', 'Connect Claude Code')
        : mark(current) + names[current] + (page === 'usage' ? t(' 用量', ' tokens') : '')
  head.innerHTML = `${home ? brand : action('back', t('返回', 'Back'))}<h1>${title}</h1>
 ${action('pin', prefs.pin ? t('取消置顶', 'Unpin') : t('固定面板，保持置顶', 'Pin panel'), prefs.pin)}
 ${page === 'settings' ? '' : action('settings', t('设置', 'Settings'))}${action('close', t('收起面板', 'Hide panel'))}`
  foot.innerHTML = footer()
}
function mount(html: string) {
  const top = body.scrollTop
  const active = document.activeElement as HTMLElement
  const focus = active?.matches('#body button,#body select,#body input')
    ? Array.from(body.querySelectorAll('button,select,input')).indexOf(active)
    : -1
  body.innerHTML = html
  body.scrollTop = top
  if (focus >= 0)
    body.querySelectorAll<HTMLElement>('button,select,input')[focus]?.focus({ preventScroll: true })
}
async function loadUsage() {
  const id = ++request
  mount(`<p class="muted">${t('正在统计本机用量…', 'Counting local tokens…')}</p>`)
  try {
    const report = await invoke<UsageReport>('usage', { index: current, kind })
    if (id !== request || page !== 'usage') return
    if (current === 3) {
      renderUsage(
        body,
        report,
        prefs.language,
        t(
          '仅统计本机 Harness 记录中的 DeepSeek 请求，按消息去重，含缓存读取。实际扣费以账号账单为准。',
          'Local DeepSeek Harness requests. Deduplicated, including cache reads. See your account for charges.',
        ),
        false,
        true,
      )
      return
    }
    renderUsage(
      body,
      report,
      prefs.language,
      current === 2
        ? t(
            '仅统计本机 Antigravity 的 Gemini 请求。默认合并桌面与命令行记录并去重。含缓存读取，思考计入输出。',
            'Gemini only. Local desktop and CLI records are deduplicated by default. Includes cache reads. Output includes thinking.',
          )
        : t(
            '仅统计本机日志，含缓存读取。不同模型的额度消耗率可能不同。',
            'Local logs only, including cache reads. Quota costs vary by model.',
          ),
      current === 2,
    )
  } catch {
    if (id === request)
      body.textContent =
        current === 2
          ? t(
              '暂时无法读取本机 Gemini 用量记录。请打开 Antigravity 后刷新。',
              'Gemini records unavailable. Open Antigravity and refresh.',
            )
          : t('暂时无法统计用量，请刷新。', 'Unable to count usage. Refresh to retry.')
  }
}
function render() {
  const showFive = visiblePeriods(0).length === 2
  if (page === 'usage' && current === 0 && !showFive) kind = 'weekly'
  const key =
    page + current + kind + JSON.stringify(prefs) + showFive + (page === 'settings' ? auto : '')
  const changed = key !== lastKey
  if (changed) {
    layout()
    body.className = page + ' p' + current
    if (page === 'settings') mount(settings())
    if (page === 'connect') {
      mount(`<section class="extra setup-help">
    <b>${t('在 Claude Code 中启用额度状态栏', 'Enable the quota status line')}</b>
    <p>${t('先把程序放到固定位置。将下面的 statusLine 字段合并到 ~/.claude/settings.json。已有自定义状态栏时，请先保留原配置。', 'Keep the app at a stable path. Merge the statusLine field into ~/.claude/settings.json. Keep a backup of any custom status line.')}</p>
    <pre tabindex="0">${escapeText(claudeExample || t('请参考 README 中的示例。', 'Use the README example.'))}</pre>
    ${claudeExample ? `<button class="link" data-action="copy-example">${t('复制配置', 'Copy configuration')}</button>` : ''}
    <p>${t('下次 Claude Code 回复并提供额度时，浮窗会显示记录时间。没有额度读数也可查本机用量。', 'The next reply containing limits will show its timestamp here. Local token records are also available without limits.')}</p>
   </section>`)
    }
    if (page !== 'usage') usageKey = ''
    lastKey = key
  }
  if (page === 'usage') {
    const b = bucket(current, kind)
    const next = [current, kind, prefs.language, b?.resets_at_ms, remaining(current, b)].join(':')
    if (next !== usageKey) {
      usageKey = next
      void loadUsage()
    }
  }
  const busy = page === 'home' ? rows.some((r) => r.busy) : page === 'detail' && rows[current].busy
  foot.classList.toggle('busy', busy)
  const refresh = foot.querySelector<HTMLButtonElement>('[data-action=refresh]')
  if (refresh) refresh.disabled = busy
  if (page !== 'home' && page !== 'detail') return
  const stamp = rows
    .map((r, i) => [
      r.snapshot.observed_at_ms,
      r.status,
      r.next_ms,
      fresh(i),
      ...periods.map((k) => remaining(i, bucket(i, k))),
      ...r.snapshot.extra.map((b) => remaining(i, b)),
      JSON.stringify(r.snapshot.wallets),
    ])
    .join('|')
  if (changed || stamp !== lastRead) {
    if (page === 'home') mount(names.map((_, i) => card(i)).join(''))
    else mount(detail(current))
    lastRead = stamp
  }
}
function go(next: string) {
  if (next !== page) {
    request++
    body.scrollTop = 0
    lastKey = ''
  }
  page = next
  render()
}
function back() {
  if (page === 'connect') {
    go('detail')
    return
  }
  if (page === 'home') void win.hide()
  else go(page === 'usage' ? 'detail' : 'home')
}
head.addEventListener('mousedown', (e) => {
  if (e.button === 0 && !(e.target as Element).closest('button')) {
    if (prefs.mini) void invoke('drag_pair')
    else void win.startDragging()
  }
})
panel.addEventListener('click', (e) => {
  const button = (e.target as HTMLElement).closest<HTMLButtonElement>('button')
  if (!button || button.disabled) return
  const d = button.dataset
  if (d.provider != null) {
    current = Number(d.provider)
    go('detail')
    return
  }
  if (d.mode) {
    void change('mode', d.mode).catch(failed)
    return
  }
  if (d.usage) {
    kind = d.usage as Period
    go('usage')
    return
  }
  switch (d.action) {
    case 'close':
      void win.hide()
      break
    case 'back':
      back()
      break
    case 'claude-example':
      void invoke<string | null>('claude_settings_example')
        .then((value) => {
          if (page === 'detail' && current === 1) {
            claudeExample = value || ''
            go('connect')
          }
        })
        .catch(failed)
      break
    case 'copy-example':
      void navigator.clipboard
        .writeText(claudeExample)
        .then(() => toast(t('已复制', 'Copied')))
        .catch(() => toast(t('请选中文字后复制', 'Select the text to copy')))
      break
    case 'pin':
      void change('pin', !prefs.pin).catch(failed)
      break
    case 'settings':
      go('settings')
      break
    case 'refresh':
      if (page === 'usage') {
        void loadUsage()
        break
      }
      void invoke('refresh', { index: page === 'home' ? null : current }).catch(failed)
      break
    case 'exit':
      void invoke('quit')
      break
  }
})
body.addEventListener('input', (e) => {
  const target = e.target as HTMLInputElement
  if (target.type === 'range') {
    el('output').textContent = target.value + '%'
    document.documentElement.style.setProperty('--opacity', String(Number(target.value) / 100))
  }
})
body.addEventListener('change', async (e) => {
  const target = e.target as HTMLInputElement
  const k = target.dataset.pref
  try {
    if (k === 'auto') {
      await (target.checked ? enable() : disable())
      auto = await isEnabled()
      render()
      return
    }
    if (target.dataset.interval != null) {
      const v = [...prefs.intervals]
      v[Number(target.dataset.interval)] = Number(target.value)
      await change('intervals', v)
    } else if (k)
      await change(
        k as keyof Prefs,
        target.type === 'checkbox'
          ? target.checked
          : target.type === 'range'
            ? Number(target.value)
            : target.value,
      )
  } catch {
    lastKey = ''
    render()
    document.documentElement.style.setProperty('--opacity', String(prefs.opacity / 100))
    failed()
  }
})
document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') back()
  if ((e.ctrlKey && e.key === 'r') || e.key === 'F5') {
    e.preventDefault()
    foot.querySelector<HTMLButtonElement>('[data-action=refresh]')?.click()
  }
})
document.addEventListener('contextmenu', (e) => e.preventDefault())
async function start() {
  await listen<string>('page', (e) => {
    if (prefs && rows.length === names.length) go(e.payload)
    else page = e.payload
  })
  await connect(render)
  void isEnabled()
    .then((v) => {
      auto = v
      render()
    })
    .catch(() => {})
  setInterval(() => {
    if (document.hidden) return
    const sec = String(Math.floor(Date.now() / 1000))
    if (sec === lastSecond) return
    lastSecond = sec
    render()
    if (page === 'home')
      body.querySelectorAll<HTMLElement>('[data-reset]').forEach((node) => {
        if (Number(node.dataset.reset))
          node.querySelector('span')!.textContent = countdown(Number(node.dataset.reset))
      })
  }, 1000)
}
void start().catch(() => {
  body.innerHTML = '<button data-reload>Quota Trio · 点击重试</button>'
  el('[data-reload]').onclick = () => location.reload()
})
