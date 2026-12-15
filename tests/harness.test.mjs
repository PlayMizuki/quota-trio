import { test } from 'node:test'
import assert from 'node:assert/strict'
import { mkdtempSync, writeFileSync, unlinkSync, rmdirSync } from 'node:fs'
import { join } from 'node:path'
import { tmpdir } from 'node:os'
import { zstdCompressSync } from 'node:zlib'
import { readAccount } from '../harness/wallet.mjs'
import { scan } from '../harness/usage.mjs'

test('wallet probe calls getBalance only, discards unneeded fields', async () => {
  const calls = []
  const account = {
    async getBalance(args) {
      calls.push(args)
      return {
        status: 'ready',
        name: 'private',
        value: [
          { currency: 'CNY', balance: '0E-16', owner: 'private' },
          { currency: 'USD', balance: '2.40' },
        ],
        bonusWallets: [{ currency: 'CNY', balance: '3.21', id: 'private' }],
      }
    },
  }
  assert.deepEqual(await readAccount(account, 'version'), {
    status: 'ok',
    paid: [
      { currency: 'CNY', balance: '0E-16' },
      { currency: 'USD', balance: '2.40' },
    ],
    gifts: [{ currency: 'CNY', balance: '3.21' }],
  })
  assert.equal(calls.length, 1)
  assert.deepEqual(Object.keys(calls[0]).sort(), ['locale', 'timezoneOffsetSeconds', 'version'])
})
test('unavailable wallet and malformed values cannot be misread as zero', async () => {
  const get = (obj) => readAccount({ getBalance: async () => obj }, 'test')
  assert.deepEqual(await get(null), { status: 'not-logged-in' })
  assert.deepEqual(await get({ status: 'loading' }), { status: 'network-error' })
  for (const balance of ['NaN', '1.2abc', null, '1e40', -5, 'Infinity', '']) {
    await assert.rejects(
      get({ status: 'ready', value: [{ currency: 'USD', balance }], bonusWallets: [] }),
    )
  }
  await assert.rejects(
    get({ status: 'ready', value: [], bonusWallets: [{ currency: 'EUR', balance: '1' }] }),
  )
})
const now = Date.now()
const frame = (rec) => zstdCompressSync(Buffer.from(JSON.stringify(rec) + '\n'))
const header = {
  type: 'model/selection',
  data: { provider: 'deepseek-account', model: 'deepseek-flash', reasoningEffort: 'high' },
}
const msg = (id, age = 0, source) => ({
  type: 'assistant/message',
  time: now - age * 3600000,
  data: {
    message: { id, source, content: 'never-include-this' },
    usage: {
      inputTokens: 10,
      cacheReadTokens: 3,
      cacheWriteTokens: 1,
      outputTokens: 4,
      totalTokens: 18,
    },
  },
})
function fixture(t, ...blocks) {
  const dir = mkdtempSync(join(tmpdir(), 'trio-usage-'))
  const file = join(dir, 'session.v4.jsonl.zstd')
  writeFileSync(file, Buffer.concat(blocks.map((b) => (Buffer.isBuffer(b) ? b : frame(b)))))
  t.after(() => {
    unlinkSync(file)
    rmdirSync(dir)
  })
  return dir
}
test('local report deduplicates across two roots and ignores third-party usage and prompt data', (t) => {
  const roots = [
    fixture(t, header, msg('1'), msg('old', 169), msg('earlier', 6), msg('out', -1)),
    fixture(
      t,
      header,
      msg('1'),
      msg('2'),
      msg('3', 0, { provider: 'third-party', model: 'deepseek-flash' }),
    ),
  ]
  const short = scan('five-hour', roots, now),
    week = scan('weekly', roots, now)
  assert.equal(short.partial, false)
  assert.equal(short.total.requests, 2)
  assert.equal(short.rows[0].model, 'deepseek-flash')
  assert.equal(short.rows[0].effort, 'high')
  assert.equal(short.total.total, 36)
  assert.equal(week.total.total, 54)
  assert.equal(week.total.requests, 3)
  assert.equal(week.total.cache_read, 9)
  assert.equal(week.used_percent, null)
  assert.equal(week.rolling, true)
  assert(!JSON.stringify(week).includes('never-include-this'))
  assert(!JSON.stringify(week).includes('trio-usage-'))
  assert.throws(() => scan('hour', roots, now))
})
test('truncated frame and bad counts are marked as partial, other records survive', (t) => {
  const wrong = msg('b')
  wrong.data.usage.totalTokens = 0
  const dirs = [
    fixture(t, header, msg('a'), wrong),
    fixture(t, header, msg('c'), frame(msg('d')).subarray(0, 7)),
  ]
  const week = scan('weekly', dirs, now)
  assert.equal(week.partial, true)
  assert.equal(week.total.requests, 2)
  assert.equal(week.total.total, 36)
})
