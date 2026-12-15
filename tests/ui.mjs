import { chromium } from 'playwright'
import assert from 'node:assert/strict'
import { mkdirSync, readFileSync } from 'node:fs'
import { resolve } from 'node:path'
mkdirSync('previews', { recursive: true })
const browser = await chromium.launch({
  channel: process.env.BROWSER_CHANNEL || undefined,
  headless: true,
})
const errors = []
async function setup(orb, theme, language = 'zh-CN') {
  const pg = await browser.newPage({
    viewport: orb ? { width: 314, height: 52 } : { width: 380, height: 526 },
    colorScheme: theme,
    timezoneId: 'UTC',
    deviceScaleFactor: 1.5,
  })
  await pg.clock.setFixedTime(new Date('2030-01-08T09:41:30Z'))
  pg.on('pageerror', (e) => errors.push(String(e)))
  pg.setDefaultTimeout(4000)
  await pg.route('**/*', (route) => {
    const name = new URL(route.request().url()).pathname
    if (!/^\/(assets\/[\w.-]+|orb.html|index.html)$/.test(name)) return route.abort()
    return route.fulfill({ path: resolve('dist' + name) })
  })
  await pg.addInitScript(
    ({ orb, language }) => {
      const events = {},
        callbacks = [],
        commands = []
      const prefs = {
        theme: 'system',
        language,
        mode: 'five-hour',
        intervals: [30, 60, 30, 120],
        codex_five_hour: 'auto',
        opacity: 100,
        motion: true,
        dock: true,
        mini: true,
        pin: false,
      }
      function bucket(kind, n, sec) {
        return { kind, remaining_percent: n, resets_at_ms: sec ? Date.now() + sec * 1000 : null }
      }
      const rows = [0, 1, 2].map((i) => ({
        status: 'connected',
        revision: 1,
        next_ms: Date.now() + 30000,
        snapshot: {
          source: ['app-server', 'statusline', 'api'][i],
          observed_at_ms: Date.now() - i * 3500,
          five_hour: bucket('five-hour', [96, 71, 82][i], 14800 - i * 3210),
          long_window: bucket('weekly', [86, 42, 78][i], 435000 - i * 99000),
          extra: i === 2 ? [bucket('3p-weekly', 100, null), bucket('3p-5h', 100, null)] : [],
        },
      }))
      rows[0].snapshot.five_hour = null
      rows.push({
        status: 'connected',
        revision: 1,
        next_ms: Date.now() + 120000,
        snapshot: {
          source: 'harness',
          observed_at_ms: Date.now() - 4000,
          five_hour: null,
          long_window: null,
          extra: [],
          wallets: [{ currency: 'CNY', paid: 24.83, granted: 6.25, total: 31.08 }],
        },
      })
      const emit = (name, payload) => events[name]?.({ payload: structuredClone(payload) })
      Object.assign(window, {
        emit,
        rows,
        commands,
        prefs,
        __TAURI_INTERNALS__: {
          metadata: { currentWindow: { label: orb ? 'orb' : 'main' } },
          transformCallback: (cb) => callbacks.push(cb) - 1,
          invoke: async (name, args) => {
            commands.push(name)
            if (name === 'tooltip') window.tray = args.text
            if (name === 'plugin:event|listen') {
              events[args.event] = callbacks[args.handler]
              return 1
            }
            if (name === 'initial') return structuredClone([prefs, rows])
            if (name === 'claude_settings_example')
              return '{"statusLine":{"type":"command","command":"example --claude-statusline"}}'
            if (name === 'get_orb_dock') return 'none'
            if (name === 'update') {
              prefs[args.key] = args.value
              emit('prefs', structuredClone(prefs))
              return prefs
            }
            if (name === 'plugin:autostart|is_enabled') return false
            if (name === 'usage') {
              if (args.index === 3) {
                const row = {
                  model: 'deepseek-flash',
                  effort: 'high',
                  total: 121544,
                  requests: 12,
                  input: 34500,
                  cache_read: 81000,
                  cache_write: 0,
                  output: 6044,
                  reasoning: 0,
                }
                return {
                  kind: args.kind,
                  start_ms: Date.now() - 120000,
                  used_percent: null,
                  rolling: true,
                  rows: [row],
                  total: row,
                }
              }
              if (args.index === 2) {
                const row = {
                  model: 'Gemini 4 Neon',
                  effort: 'xhigh',
                  total: 2465000,
                  requests: 12,
                  input: 345000,
                  cache_read: 2100000,
                  cache_write: 0,
                  output: 20000,
                  reasoning: 9500,
                }
                const rolling = !rows[2].snapshot.five_hour.resets_at_ms
                return {
                  kind: args.kind,
                  start_ms: Date.now() - 120000,
                  used_percent: rolling ? null : 11.2,
                  rolling,
                  rows: [row],
                  total: row,
                }
              }
              const row = {
                model: 'gpt-6',
                effort: 'high',
                total: 3123456,
                requests: 20,
                input: 87000,
                cache_read: 3000000,
                cache_write: 0,
                output: 36456,
                reasoning: 9500,
              }
              return {
                kind: args.kind,
                start_ms: Date.now() - 120000,
                used_percent: 8,
                rows: [row],
                total: row,
              }
            }
          },
        },
      })
    },
    { orb, language },
  )
  await pg.goto('http://trio.test/' + (orb ? 'orb' : 'index') + '.html')
  await pg.waitForSelector(orb ? '.meter b:not(:empty)' : '.card')
  return pg
}
async function shot(pg, name) {
  await pg.screenshot({
    path: 'previews/' + name + '.png',
    omitBackground: true,
    animations: 'disabled',
  })
}
try {
  for (const theme of ['light', 'dark']) {
    const pg = await setup(false, theme)
    await shot(pg, theme)
    assert.equal(await pg.locator('.card').count(), 4)
    assert.match(await pg.innerText('.card.p1'), /记录于 09:41/)
    assert.equal(await pg.locator('.metric').count(), 5)
    assert.equal(await pg.locator('.card.p0 .metric').count(), 1)
    assert.match(await pg.innerText('.card.p0'), /86%/)
    assert.doesNotMatch(await pg.innerText('.card.p0'), /5 小时/)
    assert.match(await pg.innerText('.card.p3'), /¥31.08/)
    assert.doesNotMatch(await pg.innerText('.card.p3'), /%|5 小时|每周/)
    assert.ok(await pg.locator('#body').evaluate((n) => n.scrollHeight <= n.clientHeight + 1))
    await pg.click('[data-mode=weekly]')
    assert.equal(await pg.getAttribute('[data-mode=weekly]', 'aria-pressed'), 'true')
    await pg.click('[data-provider="0"]')
    assert.equal(await pg.locator('[data-usage]').count(), 1)
    await pg.click('[data-usage=weekly]')
    await pg.waitForSelector('.usage-total')
    assert.equal(await pg.locator('[data-usage=five-hour]').count(), 0)
    await pg.keyboard.press('Escape')
    await pg.keyboard.press('Escape')
    await pg.click('[data-action=settings]')
    assert.equal(await pg.locator('[data-interval]').count(), 4)
    await pg.selectOption('[data-pref=codex_five_hour]', 'show')
    await pg.click('[data-action=back]')
    assert.equal(await pg.locator('.p0.card .metric').count(), 2)
    await pg.evaluate(() => {
      const row = window.rows[0]
      row.snapshot.five_hour = {
        kind: 'five-hour',
        remaining_percent: 63,
        resets_at_ms: Date.now() + 600000,
      }
      row.revision++
      window.emit('reading', [0, row])
    })
    await pg.click('[data-action=settings]')
    await pg.selectOption('[data-pref=codex_five_hour]', 'hide')
    await pg.click('[data-action=back]')
    assert.equal(await pg.locator('.p0.card .metric').count(), 1)
    await pg.click('[data-action=settings]')
    await pg.selectOption('[data-pref=codex_five_hour]', 'auto')
    await pg.click('[data-action=back]')
    assert.equal(await pg.locator('.p0.card .metric').count(), 2)
    await shot(pg, 'codex-both-' + theme)
    await pg.click('[data-provider="0"]')
    await pg.click('[data-usage="five-hour"]')
    await pg.waitForSelector('.usage-total')
    await pg.click('[data-usage="weekly"]')
    await pg.waitForSelector('.usage-total')
    await shot(pg, 'usage-' + theme)
    await pg.keyboard.press('Escape')
    await pg.keyboard.press('Escape')
    await pg.click('[data-provider="2"]')
    assert.equal(await pg.locator('.extra').count(), 2)
    assert.equal(await pg.locator('[data-usage]').count(), 2)
    assert.doesNotMatch(await pg.innerText('#body'), /Claude|GPT|3p-/)
    await shot(pg, 'gemini-' + theme)
    await pg.click('[data-usage="five-hour"]')
    await pg.waitForSelector('.token-grid')
    assert.match(await pg.innerText('.usage-total'), /2,465,000/)
    assert.match(await pg.innerText('.usage-model'), /Gemini 4 Neon/)
    assert.match(await pg.innerText('#body'), /桌面与命令行记录并去重/)
    assert.doesNotMatch(await pg.innerText('#body'), /Claude|GPT|3p-/)
    await shot(pg, 'gemini-usage-' + theme)
    await pg.click('[data-usage="weekly"]')
    await pg.waitForSelector('.token-grid')
    assert.equal(await pg.getAttribute('[data-usage=weekly]', 'aria-pressed'), 'true')
    await pg.evaluate(() => {
      window.rows[2].snapshot.five_hour.resets_at_ms = null
      window.rows[2].revision++
      window.emit('reading', [2, window.rows[2]])
    })
    await pg.click('[data-usage="five-hour"]')
    await pg.waitForSelector('.usage-range')
    assert.match(await pg.innerText('.usage-range'), /最近 5 小时/)
    assert.equal(await pg.locator('.usage-rate').count(), 0)
    await pg.keyboard.press('Escape')
    await pg.keyboard.press('Escape')
    await pg.click('[data-provider="3"]')
    assert.match(await pg.innerText('#body'), /¥6.25/)
    assert.match(await pg.innerText('#body'), /¥24.83/)
    assert.equal(await pg.locator('.wallet-detail .split').count(), 1)
    await shot(pg, 'deepseek-' + theme)
    await pg.click('[data-usage=weekly]')
    await pg.waitForSelector('.token-grid')
    assert.match(await pg.innerText('#body'), /DeepSeek Flash/)
    assert.match(await pg.innerText('.usage-range'), /近 7 天/)
    assert.doesNotMatch(await pg.innerText('#body'), /官方周期暂不可用|Gemini|Claude/)
    await shot(pg, 'deepseek-usage-' + theme)
    await pg.click('[data-usage=five-hour]')
    await pg.waitForSelector('.token-grid')
    assert.match(await pg.innerText('.usage-range'), /近 5 小时/)
    await pg.keyboard.press('Escape')
    await pg.keyboard.press('Escape')
    await pg.evaluate(() => {
      const row = window.rows[3]
      row.snapshot.wallets.push({ currency: 'USD', paid: 0.0001, granted: 0, total: 0.0001 })
      row.revision++
      window.emit('reading', [3, row])
    })
    assert.match(await pg.innerText('.card.p3'), /<\$0.01/)
    await pg.click('.card.p3')
    assert.equal(await pg.locator('.wallet-detail').count(), 2)
    await pg.evaluate(() => {
      window.prefs.hide_balance = true
      window.emit('prefs', window.prefs)
    })
    assert.doesNotMatch(await pg.innerHTML('#body'), /¥|\$0\.01|31\.08|24\.83|6\.25|wallet-detail/)
    assert.match(await pg.innerText('#body'), /余额已隐藏/)
    await pg.keyboard.press('Escape')
    assert.doesNotMatch(await pg.innerHTML('.card.p3'), /¥|\$0\.01|31\.08|24\.83|6\.25/)
    await pg.click('[data-action=settings]')
    await pg.locator('[data-pref=hide_balance]').uncheck()
    await pg.click('[data-action=back]')
    assert.match(await pg.innerText('.card.p3'), /¥31.08/)
    await pg.click('.card.p3')
    await pg.keyboard.press('Escape')
    await pg.evaluate(() => {
      const row = window.rows[3]
      row.snapshot.wallets = []
      row.status = 'not-logged-in'
      row.revision++
      window.emit('reading', [3, row])
    })
    assert.doesNotMatch(await pg.innerText('.card.p3'), /¥|0\.00/)
    await pg.click('[data-action=settings]')
    await shot(pg, 'settings-' + theme)
    await pg.selectOption('[data-pref=language]', 'en')
    await pg.click('[data-action=back]')
    await pg.setViewportSize({ width: 340, height: 300 })
    await pg.evaluate(() => {
      window.rows[1].snapshot.observed_at_ms = 1
      window.rows[1].status = 'authentication-required'
      window.rows[1].revision++
      window.emit('reading', [1, window.rows[1]])
    })
    assert.equal(await pg.locator('.p1.card .metric strong').first().textContent(), '—')
    await pg.evaluate(() => {
      let row = window.rows[1]
      row.status = 'waiting-statusline'
      row.revision++
      window.emit('reading', [1, row])
    })
    await pg.click('.card.p1')
    assert.match(await pg.innerText('#body'), /status line/)
    assert.equal(await pg.locator('[data-usage]').count(), 2)
    await pg.click('[data-action=claude-example]')
    await pg.waitForSelector('pre')
    assert.match(await pg.innerText('pre'), /--claude-statusline/)
    await pg.keyboard.press('Escape')
    await pg.keyboard.press('Escape')
    assert.ok(await pg.locator('#body').evaluate((n) => n.scrollWidth <= n.clientWidth))
    await pg.close()
    const bar = await setup(true, theme)
    assert.equal(await bar.locator('.weekly-only small').textContent(), '7d')
    assert.deepEqual(await bar.locator('.meter b').allTextContents(), [
      '86%',
      '71%',
      '82%',
      '¥31.08',
    ])
    assert.equal(await bar.locator('.p3.meter i').count(), 0)
    assert.match(await bar.getAttribute('#orb', 'title'), /DeepSeek.*¥31.08/)
    await shot(bar, 'mini-' + theme)
    await bar.evaluate(() => {
      window.prefs.hide_balance = true
      window.emit('prefs', window.prefs)
    })
    assert.equal(await bar.textContent('.meter.p3 b'), '•••')
    assert.doesNotMatch(
      await bar.evaluate(() => document.querySelector('#orb').outerHTML + window.tray),
      /¥|31\.08|24\.83|6\.25/,
    )
    await bar.evaluate(() => {
      window.prefs.hide_balance = false
      window.emit('prefs', window.prefs)
    })
    await bar.click('#period')
    assert.equal(await bar.textContent('#period'), '7d')
    assert.deepEqual(await bar.locator('.meter b').allTextContents(), [
      '86%',
      '42%',
      '78%',
      '¥31.08',
    ])
    await bar.click('#orb')
    assert.ok(await bar.evaluate(() => window.commands.includes('toggle_main_window')))
    await bar.evaluate(() => window.emit('orb-dock-updated', 'right'))
    await shot(bar, 'dock-' + theme)
    assert.equal(await bar.locator('#bar').evaluate((el) => el.offsetWidth), 12)
    await bar.evaluate(() => {
      window.emit('orb-dock-updated', 'none')
      for (const [i, row] of window.rows.entries()) {
        if (i === 3)
          row.snapshot.wallets = [{ currency: 'USD', paid: 1234.99, granted: 0, total: 1234.99 }]
        else row.snapshot.long_window.remaining_percent = [100, 99.9, 0.2][i]
        row.revision++
        window.emit('reading', [i, row])
      }
    })
    await shot(bar, 'edge-' + theme)
    assert.deepEqual(await bar.locator('.meter b').allTextContents(), [
      '100%',
      '>99%',
      '<1%',
      '$1234.99',
    ])
    await bar.click('#period')
    assert.ok(await bar.locator('#bar').evaluate((el) => el.scrollWidth <= el.clientWidth))
    await bar.close()
  }
  assert.deepEqual(errors, [])
  console.log(
    'PASS: light/dark, Codex auto/show/hide, 4 providers, balances, currencies, no-login, usage, Gemini only, dock, language, narrow screen.',
  )
} finally {
  await browser.close()
}
