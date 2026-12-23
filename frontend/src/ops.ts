import { computed, onMounted, onUnmounted, ref, shallowRef } from 'vue'
import { request } from './api/request'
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
export type AccountOps = {
  expires?: number|null
  id: string
  reason: string | null
  status: string
  groups: string[]
  observed: number | null
  auth: Job | null
  quality: Job | null
  raw: Pair
  reset: Pair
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
  forecast: { threshold?: number|null; hours: number; points: Point[]; rate: number[]; minimum: number[]; risk: number | null }
  history: Point[]
}
export const num = (v?: number | null) => (v == null ? '未知' : v.toFixed(2))
export const percent = (v?: number | null) => (v == null ? '未知' : Number((v * 100).toFixed(1)) + '%')
export const clock = (t?: number | null) =>
  t ? new Date(t + 28800000).toISOString().slice(5, 16).replace('T', ' ') : '未知'
export const countdown = (v?: number | null, at = Date.now()) => {
  if (!v || v <= at) return '待更新'
  const m = Math.ceil((v - at) / 60000)
  return (m >= 1440 ? Math.floor(m / 1440) + '天 ' : '') + Math.floor((m % 1440) / 60) + '小时 ' + (m % 60) + '分'
}
export const five = (r?: AccountOps) => (!r || r.raw[1] == null ? null : r.raw[1] === 0 ? 0 : r.raw[0])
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
              ? '缺少数据'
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
  const tests = computed<Record<string, (r: AccountOps) => boolean>>(() => ({
    eligible: (r) => !r.reason,
    ready: (r) => !!report.value?.summary.sources[1] && valid(r),
    issues: (r) =>
      r.reason === 'authorization' ||
      r.quality?.verdict === 'degraded' ||
      r.reason === 'error' ||
      (!r.reason && five(r) == null),
    five: (r) => !r.reason && five(r) === 0,
    week: (r) => !r.reason && r.raw[1] === 0,
    authorization: (r) => r.reason === 'authorization',
    quality: (r) => r.quality?.verdict === 'degraded',
    busy: (r) => !!r.auth?.busy,
    coverage: (r) => !r.reason && five(r) == null,
    today: (r) =>
      !r.reason &&
      r.reset.some((t) => t && t > time.value && clock(t).slice(0, 5) === clock(time.value).slice(0, 5)),
  }))
  const pool = computed(() =>
    filterOps.value === 'all' ? null : new Set(list.value.filter(tests.value[filterOps.value]).map((r) => r.id)),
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
