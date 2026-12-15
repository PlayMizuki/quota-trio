// Harness loads this small profile as a one-shot, independent of the desktop UI.
// The official service owns the login, transport and refresh. Only wallet amounts
// and currency codes can go to the parent process, never profile or credential data.
export const name = 'quota-trio-wallet'
export const inject = ['deepseekAccount']
const decimals = /^-?(?:\d+(?:\.\d*)?|\.\d+)(?:e[+-]?\d+)?$/i
function project(list) {
  if (!Array.isArray(list) || list.length > 10) throw Error()
  return list.map(({ currency, balance }) => {
    if (
      !['CNY', 'USD'].includes(currency) ||
      typeof balance !== 'string' ||
      balance.length > 60 ||
      !decimals.test(balance) ||
      !Number.isFinite(Number(balance)) ||
      Math.abs(Number(balance)) > 1e12
    )
      throw Error()
    return { currency, balance }
  })
}
export async function readAccount(account, version) {
  const snapshot = await account.getBalance({
    version,
    locale: 'zh-CN',
    timezoneOffsetSeconds: -new Date().getTimezoneOffset() * 60,
  })
  if (snapshot === null) return { status: 'not-logged-in' }
  if (snapshot?.status !== 'ready') return { status: 'network-error' }
  return { status: 'ok', paid: project(snapshot.value), gifts: project(snapshot.bonusWallets) }
}
export function apply(ctx) {
  const exit = ctx.get('appExit')
  if (typeof exit !== 'function') throw Error('A one-shot profile is required')
  let finished = false
  function done(data) {
    if (finished) return
    finished = true
    clearTimeout(deadline)
    process.stdout.write('TRIO_WALLET_V1 ' + JSON.stringify(data) + '\n', () => exit(0))
  }
  const deadline = setTimeout(() => done({ status: 'network-error' }), 16000)
  readAccount(ctx.deepseekAccount, process.env.DSH_CLIENT_VERSION || '0.3.0-rc.2').then(done, () =>
    done({ status: 'network-error' }),
  )
}
