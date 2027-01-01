import { computed, onMounted, onUnmounted, ref, shallowRef } from 'vue'
import { request } from './api/request'
import type { QuotaWindow, Row } from './types'
type Pair = [number | null, number | null]
type Job = {
  busy?: boolean
  verdict?: string
  result?: string
  method?: string
  status?: string
  cycle?: string
  until?: number
  at?: number
}
export type CostInfo = {
  window: string
  status: string
  usd?: number | null
  tokens?: number | null
  requests?: number | null
  unknownCount?: number
  impliedWeekUsd?: number | null
  fiveTokens?: number | null
  impliedFiveUsd?: number | null
}
export type PlanCostStats = {
  plan: string
  totalAccounts: number
  eligibleAccounts: number
  windowKinds: string[]
  pricedAccounts: number
  currentUsdTotal: number | null
  partialAccounts: number
  unknownAccounts: number
  estimated: {
    sampleCount: number
    median: number | null
    weightedMean: number | null
    p25: number | null
    p75: number | null
  }
  exhausted: {
    sampleCount: number
    median: number | null
    mean: number | null
    min: number | null
    max: number | null
  }
  unitWeekUsd: number | null
  unitWeekSource: 'exhausted' | 'estimated' | null
  unitWeekSamples: number
  unitFiveUsd: number | null
  unitFiveSamples: number
  projectedWeekTotalUsd: number | null
  projectedFiveTotalUsd: number | null
  excluded: {
    lowUsage: number
    partial: number
    unknown: number
    nonWeekly: number
    expiredWindow: number
    excludedAccount: number
  }
}
export type CostSummary = {
  at: number
  overall: {
    currentUsdTotal: number | null
    pricedAccounts: number
    partialAccounts: number
    eligibleAccounts: number
    coveredFiveAccounts: number
    coveredWeekAccounts: number
    projectedTotal: Pair
    remaining: Pair
    adjusted: Pair
    ratePerAccount: Pair
  }
  plans: PlanCostStats[]
}
export type SubscriptionInfo = {
  expiresAt?: number | null
  graceEndsAt?: number | null
  isActive?: boolean | null
  isDelinquent?: boolean | null
  delinquentSince?: number | null
  willRenew?: boolean | null
  observedAt?: number | null
  planType?: string | null
  billingPeriod?: string | null
}
export type QueueStatus = {
  at: number
  accountCount: number
  ordinaryWaiting: number
  ordinaryInFlight: number
  reservedWaiting: number
  reservedInFlight: number
  unknownCount: number
  active: {
    accountId: string
    ordinary: { waiting: number | null; inFlight: number | null }
    reserved: { waiting: number | null; inFlight: number | null }
  }[]
}
export type AccountOps = {
  expires?: number|null
  subscription?: SubscriptionInfo | null
  id: string
  reason: string | null
  status: string
  groups: string[]
  observed: number | null
  plan?: string
  cost?: CostInfo | null
  auth: Job | null
  quality: Job | null
  raw: Pair
  reset: Pair
  expiredFive?: boolean
  cards: number | null
}
export type Entry = { ref?:string; id: string; at: number; label: string }
export type Point = { at: number; balance: number[]; recovered?: number[]; unmet?: number[]; used?: number[]; coverage?: number }
export type Config = {
  enabled: boolean
  low: number
  critical: number
  forecast: number
  burst: number
  coverage: number
}
export type Settings = { configured: boolean; value: Config; version: number | null }
export type Report = {
  insights?: {
    ms?:number
    resources:({cpu:number|null;rss:number|null}|null)[]
    windows:{hours:number;used:Pair|null;duration:number;mae:Pair|null;samples:number}[]
  }
  at: number
  failedAt?: number
  ok: number[]
  errors: string[]
  retry: number
  synced: number
  attempt: number
  compact: boolean
  costSummary?: CostSummary | null
  alerts: { level: number; count: number; kind: string; at: number }[]
  summary: {
    total: number
    eligible: number
    ready: number | null
    exhausted: number
    auth: number
    degraded: number | null
    checked: number
    missing: number
    balance: Pair
    adjusted: Pair
    coverage: number
    sources: boolean[]
    risk: number | null
  }
}
export type Trend = {
  forecast: {
    threshold?: number | null
    hours: number
    mode?: string
    coveredHours?: number
    dayScale?: number[]
    points: Point[]
    rate: number[]
    minimum: number[]
    risk: number | null
  }
  history: Point[]
}
export const num = (v?: number | null) => (v == null ? '未知' : v.toFixed(2))
export const usd = (v?: number | null) =>
  v == null || !Number.isFinite(v)
    ? '未知'
    : '$' + v.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 })
export const usageWindowLabels: Record<string, string> = {
  weekly: '周限周期',
  monthly: '月周期',
  daily: '近 24 小时',
  recent_week: '近 7 天',
  general: '累计',
  quota: '额度周期',
}
export const costLabel = (c?: CostInfo | null) =>
  !c || c.usd == null ? '未知' : usd(c.usd) + (c.status === 'partial' ? '*' : '')
export const costWindowLabel = (w?: string) => (w ? usageWindowLabels[w] || w : '未知窗口')
export const percent = (v?: number | null) => (v == null ? '未知' : Number((v * 100).toFixed(1)) + '%')
export const clock = (t?: number | null) =>
  t ? new Date(t + 28800000).toISOString().slice(5, 16).replace('T', ' ') : '未知'
export const countdown = (v?: number | null, at = Date.now()) => {
  if (!v || v <= at) return '待更新'
  const m = Math.ceil((v - at) / 60000)
  return (m >= 1440 ? Math.floor(m / 1440) + '天 ' : '') + Math.floor((m % 1440) / 60) + '小时 ' + (m % 60) + '分'
}
export const five = (r?: AccountOps) => (!r || r.raw[1] == null ? null : r.raw[1] === 0 ? 0 : r.raw[0])
const isCodexKey = (key: string) => key.split(':')[0]?.toLowerCase() === 'codex'
const uniqueQuotaWindow = (row: Row | undefined, seconds: number): QuotaWindow | undefined => {
  const matches = row?.quota?.windows.filter((w) => w.window_seconds === seconds && isCodexKey(w.key)) ?? []
  return matches.length === 1 ? matches[0] : undefined
}
const validUsed = (w: QuotaWindow | undefined) =>
  w?.used_percent != null && w.used_percent >= 0 && w.used_percent <= 100
const isExpiredWindow = (w: QuotaWindow | undefined, at: number) =>
  validUsed(w) && w!.reset_at_ms != null && w!.reset_at_ms <= at
const remainingRatio = (w: QuotaWindow | undefined, at: number): number | null => {
  if (!validUsed(w)) return null
  if (w!.reset_at_ms != null && w!.reset_at_ms <= at) return null
  return (100 - w!.used_percent!) / 100
}
export function overlay(row: Row | undefined, op: AccountOps | undefined, at = Date.now()): AccountOps | undefined {
  if (!op) return undefined
  if (op.reason) return op
  const w5 = uniqueQuotaWindow(row, 18000)
  const w7 = uniqueQuotaWindow(row, 604800)
  const observed = row?.quota?.observed_at_ms ?? null
  if (observed != null && observed > (op.observed ?? 0)) {
    const raw: Pair = [op.raw[0], op.raw[1]]
    const reset: Pair = [op.reset[0], op.reset[1]]
    const windows: [QuotaWindow | undefined, 0 | 1][] = [
      [w5, 0],
      [w7, 1],
    ]
    for (const [w, idx] of windows) {
      if (!w) continue
      const r = remainingRatio(w, at)
      if (r != null) {
        raw[idx] = r
        reset[idx] = w.reset_at_ms != null && w.reset_at_ms > at ? w.reset_at_ms : null
      } else if (isExpiredWindow(w, at)) {
        raw[idx] = null
        reset[idx] = null
      }
    }
    const expiredFive = raw[0] == null && raw[1] != null && isExpiredWindow(w5, at)
    return { ...op, raw, reset, observed, expiredFive }
  }
  if (!op.expiredFive && op.raw[0] == null && op.raw[1] != null && isExpiredWindow(w5, at)) {
    return { ...op, expiredFive: true }
  }
  return op
}
export const pendingFive = (r?: AccountOps) =>
  !!r && !r.reason && r.raw[1] != null && r.raw[1] !== 0 && r.raw[0] == null && !!r.expiredFive
export function matchesOps(key: string, r: AccountOps | undefined, at = Date.now()): boolean {
  if (key === 'all') return true
  if (!r) return false
  switch (key) {
    case 'eligible':
      return !r.reason
    case 'ready':
      return valid(r)
    case 'issues':
      return (
        r.reason === 'authorization' ||
        r.quality?.verdict === 'degraded' ||
        r.reason === 'error' ||
        (!r.reason && five(r) == null)
      )
    case 'five':
      return !r.reason && five(r) === 0
    case 'week':
      return !r.reason && r.raw[1] === 0
    case 'authorization':
      return r.reason === 'authorization'
    case 'quality':
      return r.quality?.verdict === 'degraded'
    case 'busy':
      return !!r.auth?.busy
    case 'coverage':
      return !r.reason && five(r) == null
    case 'today':
      return (
        !r.reason &&
        r.reset.some((t) => t && t > at && clock(t).slice(0, 5) === clock(at).slice(0, 5))
      )
    default:
      return false
  }
}
export const reasons: Record<string, string> = {
  disabled: '已停用',
  authorization: '授权异常',
  unsupported: '不支持',
  plan: '套餐未知',
  error: '宿主异常',
}
export const cycles: Record<string, string> = {
  normal: '正常',
  logging_out: '处理中',
  cooling: '冷却中',
  reauthing: '授权中',
  rechecking: '复检中',
  review: '待复核',
  cancelled: '已取消',
}
export const statuses: Record<string, string> = {
  queued: '排队中',
  running: '进行中',
  success: '成功',
  succeeded: '成功',
  failed: '失败',
  cancelled: '取消',
  completed: '完成',
}
export const valid = (r: AccountOps) =>
  !r.reason && r.status === 'normal' && r.quality?.verdict !== 'degraded' && (five(r) ?? 0) > 0
export const quality = (r?: AccountOps) =>
  r?.quality?.busy
    ? '检测中'
    : r?.quality?.verdict === 'degraded'
      ? '确认降智'
      : r?.quality?.result === 'suspected'
        ? '疑似降智'
        : r?.quality?.status === 'failed'
          ? '检测失败'
          : r?.quality?.verdict === 'no_match'
            ? '正常'
            : r?.quality
              ? '待确认'
              : '未检测'
export const auth = (r?: AccountOps) =>
  !r
    ? '未知'
    : r.auth?.busy
      ? cycles[r.auth.cycle || ''] || '处理中'
      : r.reason === 'authorization'
        ? '授权异常'
        : r.reason
          ? '未知'
          : '未见异常'
export const health = (r?: AccountOps) =>
  !r
    ? '待采集'
    : r.reason
      ? reasons[r.reason]
      : r.quality?.verdict === 'degraded'
        ? '确认降智'
        : r.raw[1] === 0
          ? '周限已满'
          : five(r) === 0
            ? '5h 已满'
            : five(r) == null
              ? r.expiredFive && r.raw[1] != null
                ? '待刷新'
                : '缺少数据'
              : r.status !== 'normal'
                ? '暂不可用'
                : '正常'
export const labels: Record<string, string> = {
  capacity: '可用额度不足',
  risk: '未来 6 小时容量预警',
  authorization: '授权异常',
  quality: '确认降智',
  coverage: '数据覆盖不足',
  source: '插件不可用',
}
export const get = <T>(name: string, query = '') =>
  request('GET', 'api/ops/' + name, undefined, query) as Promise<T>
export const post = <T>(name: string, data: unknown) => request('POST', 'api/ops/' + name, data) as Promise<T>
export function useOps() {
  const report = shallowRef<Report>(),
    trend = shallowRef<Trend>(),
    list = shallowRef<AccountOps[]>([]),
    filterOps = ref('all'),
    tab = ref('运维总览'),
    problem = ref(''),
    updating = ref(false),
    selectedOps = ref(''),
    time = ref(Date.now())
  const byId = computed(() => new Map(list.value.map((r) => [r.id, r])))
  const stale = computed(
    () => !!report.value?.failedAt || !report.value?.at || time.value - report.value.at >= 900000,
  )
  const pool = computed(() =>
    filterOps.value === 'all'
      ? null
      : new Set(
          list.value
            .filter((r) =>
              filterOps.value === 'ready'
                ? !!report.value?.summary.sources[1] && valid(r)
                : matchesOps(filterOps.value, r, time.value),
            )
            .map((r) => r.id),
        ),
  )
  async function update() {
    if (updating.value) return
    updating.value = true
    try {
      const v = await get<Report>('overview')
      if (!v?.summary || !Array.isArray(v.summary.balance)) throw Error('运维数据格式不正确')
      if (v.at && report.value?.at !== v.at) {
        const rows: AccountOps[] = []
        for (;;) {
          const p = await get<{ total: number; items: AccountOps[] }>(
            'accounts',
            'at=' + v.at + '&offset=' + rows.length,
          )
          rows.push(...p.items)
          if (rows.length === p.total) break
          if (!p.items.length || rows.length > 10000) throw Error('账号分页异常')
        }
        const data = await get<Trend>('forecast', 'at=' + v.at)
        list.value = rows
        trend.value = data
      }
      report.value = v
      problem.value = v.failedAt ? '采样失败 · ' + clock(v.failedAt) + '，保留上次快照并等待重试' : ''
    } catch (e) {
      problem.value = (e as Error).message
    } finally {
      updating.value = false
      time.value = Date.now()
    }
  }
  let timer: number
  onMounted(() => {
    void update()
    timer = window.setInterval(() => {
      time.value = Date.now()
      if (!document.hidden) void update()
    }, 60000)
  })
  onUnmounted(() => clearInterval(timer))
  return { report, trend, list, byId, tab, filterOps, selectedOps, problem, update, updating, time, stale, pool }
}
export type Ops = ReturnType<typeof useOps>
