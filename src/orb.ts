import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import {
  connect,
  el,
  t,
  rows,
  prefs,
  visiblePeriods,
  label,
  mark,
  remaining,
  percent,
  bucket,
  names,
  status,
  change,
  wallets,
  walletText,
} from './shared'
import './orb.css'

const bar = el('#bar'),
  orb = el('#orb'),
  period = el('#period')
let dock = 'none',
  dockVersion = 0,
  tip = ''
orb.innerHTML = names
  .map(
    (_, i) =>
      `<span class="meter p${i}">${mark(i)}<b></b><small hidden>7d</small>${i === 3 ? '' : '<i></i>'}</span>`,
  )
  .join('')
const meters = Array.from(orb.querySelectorAll<HTMLElement>('.meter'))
function render() {
  const p = prefs.mode
  period.textContent = p === 'weekly' ? '7d' : '5h'
  period.title = t('切换至', 'Switch to ') + label(p === 'weekly' ? 'five-hour' : 'weekly')
  period.setAttribute('aria-label', period.title)
  const lines = rows.map((r, i) => {
    const meter = meters[i]
    const cached = ['cache', 'session'].includes(r.snapshot.source)
    if (i === 3) {
      const list = wallets(),
        w = list[0]
      meter.classList.toggle('uncertain', cached || !w)
      meter.classList.toggle('low', !prefs.hide_balance && !!w && w.total <= 0)
      const amount = prefs.hide_balance ? '•••' : walletText(w, true) + (list.length > 1 ? '+' : '')
      meter.querySelector('b')!.textContent = amount
      meter.classList.toggle('wide', amount.length > 7)
      return `DeepSeek   ${prefs.hide_balance ? t('金额已隐藏', 'Hidden') : list.map((w) => walletText(w)).join('  ·  ') || '—'}   ${status(i)}`
    }
    const show = visiblePeriods(i)
    const effective = show.includes(p) ? p : show[0]
    const value = remaining(i, bucket(i, effective))
    meter.querySelector('small')!.hidden = effective === p
    meter.classList.toggle('weekly-only', effective !== p)
    meter.classList.toggle('uncertain', cached || value == null)
    meter.classList.toggle('low', value != null && value <= 15)
    meter.querySelector('b')!.textContent = percent(value)
    meter.style.setProperty('--level', (value ?? 0) + '%')
    const data = show.map((k) => label(k) + ' ' + percent(remaining(i, bucket(i, k)))).join('  ·  ')
    return `${names[i]}   ${data}   ${status(i)}`
  })
  const text = t('剩余额度', 'Remaining') + '\n' + lines.join('\n')
  orb.title =
    text +
    '\n' +
    t(
      '单击展开或收起，拖动移动，右键更多',
      'Click to toggle, drag to move, right-click for options',
    )
  orb.setAttribute('aria-label', text)
  if (tip !== text) {
    tip = text
    void invoke('tooltip', { text })
  }
}
function shape(side: string) {
  dock = side
  const v = ++dockVersion
  bar.dataset.dock = side
  requestAnimationFrame(() =>
    requestAnimationFrame(() => {
      if (v === dockVersion) void invoke('apply_orb_region', { side })
    }),
  )
}
let origin: [number, number] | undefined,
  dragged = false
bar.addEventListener('pointerdown', (e) => {
  if (e.button !== 0) return
  origin = [e.screenX, e.screenY]
  dragged = false
  ;(e.target as HTMLElement).setPointerCapture(e.pointerId)
})
bar.addEventListener('pointermove', (e) => {
  if (!origin || !(e.buttons & 1) || Math.hypot(e.screenX - origin[0], e.screenY - origin[1]) < 5)
    return
  dragged = true
  origin = undefined
  if ((e.target as HTMLElement).hasPointerCapture(e.pointerId))
    (e.target as HTMLElement).releasePointerCapture(e.pointerId)
  void invoke('start_orb_drag')
})
for (const event of ['pointerup', 'pointercancel', 'lostpointercapture'])
  bar.addEventListener(event, () => {
    origin = undefined
  })
bar.addEventListener('click', (e) => {
  if (dragged && e.detail > 0) return
  if (e.target === period) void change('mode', prefs.mode === 'weekly' ? 'five-hour' : 'weekly')
  else void invoke('toggle_main_window')
})
document.addEventListener('contextmenu', (e) => {
  e.preventDefault()
  void invoke('popup')
})
async function start() {
  await listen<string>('orb-dock-updated', (e) => shape(e.payload))
  const rev = dockVersion
  const side = await invoke<string>('get_orb_dock')
  if (rev === dockVersion) shape(side)
  await connect(render)
  window.addEventListener('resize', () => shape(dock))
  setInterval(render, 5000)
}
void start().catch(() => {
  orb.textContent = 'Quota Trio · ' + t('点击重试', 'Retry')
  orb.onclick = () => location.reload()
})
