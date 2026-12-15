// Token breakdown view shared by all four services.
export type UsageRow = {
  model: string
  effort: string
  requests: number
  input: number
  cache_read: number
  cache_write: number
  output: number
  reasoning: number
  total: number
}
export type UsageReport = {
  kind: string
  start_ms: number
  end_ms: number
  used_percent?: number
  rows: UsageRow[]
  total: UsageRow
  files_scanned: number
  partial?: boolean
  rolling?: boolean
}

const text = {
  en: {
    fiveHour: '5-hour window',
    weekly: 'Weekly window',
    since: 'Since',
    used: 'used',
    requests: 'requests',
    input: 'Input',
    cacheRead: 'Cache read',
    cacheWrite: 'Cache write',
    output: 'Output',
    thinking: 'thinking',
    perPercent: '1% of quota ≈',
    noCache: 'excluding cache reads',
    empty: 'No local usage recorded in this window yet.',
    loading: 'Counting tokens…',
    tokens: 'tokens',
    effort: { default: 'default' } as Record<string, string>,
  },
  'zh-CN': {
    fiveHour: '5 小时周期',
    weekly: '每周周期',
    since: '起始',
    used: '已用',
    requests: '次请求',
    input: '输入',
    cacheRead: '缓存读取',
    cacheWrite: '缓存写入',
    output: '输出',
    thinking: '思考',
    perPercent: '每 1% 额度 ≈',
    noCache: '不含缓存读取',
    empty: '本周期内本机还没有用量记录。',
    loading: '正在统计 token…',
    tokens: 'tokens',
    effort: {
      default: '默认',
      minimal: '最少',
      low: '低',
      medium: '中',
      high: '高',
      xhigh: '超高',
      max: '最大',
    } as Record<string, string>,
  },
} as const
type Lang = keyof typeof text

export function formatTokens(value: number): string {
  if (value >= 1e9) return `${(value / 1e9).toFixed(2)}B`
  if (value >= 1e6) return `${(value / 1e6).toFixed(value >= 1e8 ? 0 : value >= 1e7 ? 1 : 2)}M`
  if (value >= 1e3) return `${(value / 1e3).toFixed(value >= 1e5 ? 0 : 1)}K`
  return String(value)
}

/** `claude-opus-5-5` → `Opus 5.5`; other names are kept as they are. */
export function prettyModel(model: string): string {
  const claude = /^claude-([a-z]+)-(\d+)(?:-(\d{1,2}))?(?:-\d{8})?$/.exec(model)
  if (claude)
    return `${claude[1][0].toUpperCase()}${claude[1].slice(1)} ${claude[2]}${claude[3] ? `.${claude[3]}` : ''}`
  return model
}

function element<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className: string,
  content = '',
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag)
  node.className = className
  node.textContent = content
  return node
}

function detail(row: UsageRow, t: (typeof text)[Lang]): string {
  const parts = [`${t.input} ${formatTokens(row.input)}`]
  if (row.cache_read) parts.push(`${t.cacheRead} ${formatTokens(row.cache_read)}`)
  if (row.cache_write) parts.push(`${t.cacheWrite} ${formatTokens(row.cache_write)}`)
  parts.push(
    `${t.output} ${formatTokens(row.output)}${row.reasoning ? ` (${t.thinking} ${formatTokens(row.reasoning)})` : ''}`,
  )
  parts.push(`${row.requests} ${t.requests}`)
  return parts.map((part) => part.replaceAll(' ', '\u00a0')).join(' · ')
}

export function usageTitle(kind: string, language: string): string {
  const t = text[(language as Lang) in text ? (language as Lang) : 'en']
  return kind === 'weekly' ? t.weekly : t.fiveHour
}

export function loadingText(language: string): string {
  return text[(language as Lang) in text ? (language as Lang) : 'en'].loading
}

export function renderUsage(
  root: HTMLElement,
  report: UsageReport,
  language: string,
  note: string,
  gemini = false,
  deepseek = false,
) {
  const exactMode = gemini || deepseek
  const t = text[(language as Lang) in text ? (language as Lang) : 'en']
  root.replaceChildren()
  const summary = element('section', 'usage-summary')
  const total = element('div', 'usage-total')
  const zh = language === 'zh-CN'
  const exact = (value: number) => value.toLocaleString(language)
  total.append(
    element('b', '', exactMode ? exact(report.total.total) : formatTokens(report.total.total)),
    element('small', '', ` ${t.tokens}`),
  )
  if (report.rolling) {
    const range =
      report.kind === 'weekly'
        ? zh
          ? '最近 7 天'
          : 'Last 7 days'
        : zh
          ? '最近 5 小时'
          : 'Last 5 hours'
    summary.append(
      element(
        'div',
        'usage-range',
        range +
          (deepseek
            ? zh
              ? ' · 本机统计'
              : ' · Local records'
            : zh
              ? ' · 官方周期暂不可用'
              : ' · Quota window unavailable'),
      ),
    )
  }
  if (exactMode && !report.total.requests)
    total.textContent = zh ? '暂无本机记录' : 'No local records'
  summary.append(total)
  const used = report.used_percent
  summary.append(
    element(
      'div',
      'muted',
      `${t.since} ${new Date(report.start_ms).toLocaleString(language)}${used != null ? ` · ${t.used} ${Number(used.toFixed(gemini ? 2 : 0))}%` : ''}`,
    ),
  )
  if (exactMode && report.total.requests) {
    const c = report.total
    const cells = element('div', 'token-grid')
    for (const [name, value] of [
      [zh ? '请求次数' : 'Requests', c.requests],
      [t.input, c.input],
      [t.cacheRead, c.cache_read],
      [t.output, c.output],
    ] as const) {
      const cell = element('div', '')
      cell.append(element('small', '', name), element('b', '', exact(value)))
      cells.append(cell)
    }
    if (c.cache_write || c.reasoning) {
      for (const [name, value] of [
        [t.cacheWrite, c.cache_write],
        [zh ? '其中思考' : 'Thinking', c.reasoning],
      ] as const) {
        const cell = element('div', '')
        cell.append(element('small', '', name), element('b', '', exact(value)))
        cells.append(cell)
      }
    }
    summary.append(cells)
  }
  if (!report.partial && used != null && used >= 1 && report.total.total > 0) {
    const withoutCache = report.total.total - report.total.cache_read
    summary.append(
      element(
        'div',
        'usage-rate',
        `${t.perPercent} ${formatTokens(report.total.total / used)} · ${t.noCache} ${formatTokens(withoutCache / used)}`,
      ),
    )
  }
  root.append(summary)
  if (report.partial)
    root.append(
      element(
        'p',
        'usage-range',
        zh ? '部分记录未能读取，统计可能不完整。' : 'Some local records were unavailable.',
      ),
    )
  if (!report.rows.length) {
    root.append(
      element(
        'p',
        'muted usage-empty',
        gemini
          ? zh
            ? '此时间段未找到可统计的 Gemini 请求。其他设备上的用量不会出现在这里。'
            : 'No local Gemini requests in this period. Activity on other devices is not included.'
          : t.empty,
      ),
    )
  }
  const max = Math.max(1, ...report.rows.map((row) => row.total))
  for (const row of report.rows) {
    const item = element('section', 'usage-row')
    const head = element('div', 'usage-row-head')
    const name = element(
      'b',
      'usage-model',
      deepseek && row.model === 'deepseek-flash' ? 'DeepSeek Flash' : prettyModel(row.model),
    )
    name.title = row.model
    head.append(name)
    if (!gemini || row.effort !== 'default')
      head.append(element('span', 'usage-effort', t.effort[row.effort] ?? row.effort))
    head.append(
      element('span', 'usage-row-total', exactMode ? exact(row.total) : formatTokens(row.total)),
    )
    const bar = element('div', 'usage-bar')
    const fill = element('i', '')
    fill.style.width = `${Math.max(2, (row.total / max) * 100)}%`
    bar.append(fill)
    item.append(head, bar, element('div', 'muted usage-detail', detail(row, t)))
    root.append(item)
  }
  root.append(element('p', 'muted usage-note', note))
}
