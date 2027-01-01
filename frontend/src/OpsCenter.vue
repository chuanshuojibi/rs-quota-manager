<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ZButton } from '@codex-proxy/ui/button'
import { ZDialog } from '@codex-proxy/ui/dialog'
import { ZSwitch } from '@codex-proxy/ui/switch'
import { Activity, CalendarDays, Clock3, Gauge, RefreshCw, ShieldAlert, Users, ChevronRight } from '@lucide/vue'
import RecoveryCalendar from './RecoveryCalendar.vue'
import { recoveries } from './recovery'
import Insights from './Insights.vue'
import UsageCalendar from './UsageCalendar.vue'
import ExpiryCalendar from './ExpiryCalendar.vue'
import Trend from './Trend.vue'
import ForecastCard from './ForecastCard.vue'
import CostSummaryCard from './CostSummaryCard.vue'
import {
  countdown,
  auth,
  health,
  quality,
  clock,
  num,
  usd,
  costLabel,
  costWindowLabel,
  percent,
  five,
  overlay,
  matchesOps,
  get,
  post,
  labels,
  statuses,
  cycles,
  type Ops,
  type Entry,
  type QueueStatus,
  type Settings,
  type SubscriptionInfo,
  type Config,
} from './ops'
import type { Row } from './types'
import './ops.css'
const props = defineProps<{ ops: Ops; rows: Row[]; blocked: boolean }>()
const emit = defineEmits<{ filter: [key: string]; reload: [] }>()
const { report, trend, tab, list, byId, problem, update, updating, time, stale, selectedOps } = props.ops
const tabs = ['运维总览', '账号管理', '容量分析', '恢复日历', '到期日历', '异常中心', '设置']
const s = computed(() => report.value?.summary)
const costOverall = computed(() => report.value?.costSummary?.overall)
const forecast = computed(() => trend.value?.forecast)
const cardRateUsd = (k: number) => {
  const unit = costOverall.value?.ratePerAccount[k]
  const rate = forecast.value?.points.length ? forecast.value.rate[k] : null
  return unit != null && rate != null ? usd(unit * rate) + '/h' : null
}
const index = computed(() => new Map(props.rows.map((r) => [r.account.account_id, r])))
const name = (id: string) => index.value.get(id)?.account.email || index.value.get(id)?.account.name || id
const selected = computed(() => overlay(index.value.get(selectedOps.value), byId.value.get(selectedOps.value), time.value))
const day = ref(0),
  logs = ref<Entry[]>([]),
  history = ref<Entry[]>([]),
  config = ref<Settings>(),
  message = ref(''),
  saving = ref(false),
  action = ref(''),
  running = ref(false),
  feedback = ref(''),
  queues = ref<QueueStatus | null>(null),
  queuesLoading = ref(false),
  queuesError = ref('')
const settings: { k: Exclude<keyof Config, 'enabled'>; title: string; step: number }[] = [
  { k: 'critical', title: '严重不足（个）', step: 0.1 },
  { k: 'low', title: '容量偏低（个）', step: 0.1 },
  { k: 'forecast', title: '预测预警（个）', step: 0.1 },
  { k: 'burst', title: '10 分钟新增授权异常（个）', step: 1 },
  { k: 'coverage', title: '最低覆盖率（0.5～1）', step: 0.01 },
]
const overlaid = computed(() => list.value.map((r) => overlay(index.value.get(r.id), r, time.value)))
const metrics = computed(() => [
  {
    key: 'eligible',
    title: '有效订阅',
    value: s.value?.eligible,
    desc: '非 Free 共 ' + (s.value?.total ?? '—') + ' 个',
    icon: Users,
    tone: 'blue',
  },
  {
    key: 'ready',
    title: '当前可用',
    value: !s.value?.sources[1]
      ? null
      : overlaid.value.length
        ? overlaid.value.filter((r) => matchesOps('ready', r, time.value)).length
        : s.value?.ready,
    desc: '检测覆盖 ' + (s.value?.checked ?? 0) + ' 个',
    icon: Activity,
    tone: 'green',
  },
  {
    key: 'week',
    title: '周限耗尽',
    value: overlaid.value.length
      ? overlaid.value.filter((r) => matchesOps('week', r, time.value)).length
      : s.value?.exhausted,
    desc: '周限剩余归零',
    icon: Gauge,
    tone: 'orange',
  },
  {
    key: 'issues',
    title: '异常待查',
    value: overlaid.value.filter((r) => matchesOps('issues', r, time.value)).length,
    desc: '含缺失及异常账号',
    icon: ShieldAlert,
    tone: 'purple',
  },
])
const dueSoon = computed(() => {
  const soon = (at?: number | null) => at != null && at > time.value && at <= time.value + 86400000
  return (
    list.value.filter((r) => soon(r.subscription?.graceEndsAt)).length +
    props.rows.reduce(
      (n, r) =>
        n +
        (r.state.cards?.credits.filter((c) => c.status === 'available' && soon(Date.parse(c.expiresAt || ''))).length ??
          0),
      0,
    )
  )
})
const calendar = computed(() => recoveries(list.value, time.value))
const until = (v?: number | null) => countdown(v, time.value)
const jump = (key: string) => {
  if (['coverage', 'authorization', 'quality'].includes(key)) emit('filter', key)
  else tab.value = key === 'source' ? '设置' : '容量分析'
}
const past = ref(false)
watch(tab, () => {
  past.value = false
})
const logMode = ref('全部事件')
const shownLogs = computed(() => {
  if (logMode.value === '操作审计') return logs.value.filter((e) => e.ref)
  if (logMode.value === '全部事件') return logs.value
  const groups = new Map<string, Entry & { count: number }>()
  for (const e of logs.value) {
    if (e.ref) continue
    const key = JSON.stringify([e.id, e.label])
    const old = groups.get(key)
    if (old) old.count++
    else groups.set(key, { ...e, count: 1 })
  }
  return [...groups.values()].map((e) => ({ ...e, label: e.count > 1 ? e.label + ' × ' + e.count : e.label }))
})
const loadingLogs = ref(false)
const beijingDay = computed(() => Math.floor((time.value + 8 * 3600000) / 86400000))
watch(tab, () => {
  message.value = ''
})
watch(
  () => (tab.value === '异常中心' ? [day.value, beijingDay.value, report.value?.at] : null),
  async (selection, _, onCleanup) => {
    if (!selection) return
    let current = true
    onCleanup(() => {
      current = false
    })
    logs.value = []
    loadingLogs.value = true
    message.value = ''
    try {
      const result = await get<{ items: Entry[] }>('events', 'offset=' + selection[0])
      if (current) logs.value = result.items
    } catch (e) {
      if (current) message.value = (e as Error).message
    } finally {
      if (current) loadingLogs.value = false
    }
  },
)
watch(tab, async (value, _, onCleanup) => {
  if (value !== '设置') return
  let current = true
  onCleanup(() => {
    current = false
  })
  config.value = undefined
  try {
    const result = await get<Settings>('settings')
    if (current) config.value = result
  } catch (e) {
    if (current) message.value = (e as Error).message
  }
})
watch(selectedOps, async (id, _, onCleanup) => {
  let current = true
  onCleanup(() => {
    current = false
  })
  history.value = []
  feedback.value = ''
  action.value = ''
  if (!id) return
  try {
    const v = await get<{ events: Entry[] }>('account', new URLSearchParams({ id }).toString())
    if (current) history.value = v.events
  } catch {
    if (current) feedback.value = '历史事件暂不可用'
  }
})
async function save() {
  saving.value = true
  try {
    config.value = await post<Settings>('settings', { value: config.value?.value, version: config.value?.version })
    message.value = '已保存，下次采样生效'
  } catch (e) {
    message.value = (e as Error).message
  } finally {
    saving.value = false
  }
}
const actions: Record<string, string> = { refresh: '刷新额度', quality: '重新检测', auth: '重新授权' }
const hint: Record<string, string> = {
  refresh: '查询上游额度和重置卡，不使用重置卡。',
  quality: '会消耗真实模型额度。检测结果可能触发原插件已开启的自动处理。',
  auth: '将该账号标记为授权页面的待查看对象，2 分钟内打开「账号重新授权」确认。此处不会发起登录。',
}
async function run() {
  if (!action.value || running.value) return
  running.value = true
  try {
    await post('action', {
      accountId: selectedOps.value,
      kind: action.value,
      requestId: crypto.randomUUID(),
      confirmed: true,
    })
    feedback.value =
      action.value === 'auth'
        ? '请在 2 分钟内打开「账号重新授权」核对目标账号。'
        : action.value === 'quality'
          ? '复检已提交，结果下次采样同步。'
          : '已刷新，运维指标下次采样同步。'
    emit('reload')
  } catch (e) {
    feedback.value = (e as Error).message
  } finally {
    running.value = false
    action.value = ''
  }
}
function applySubUpdate(payload: { id: string; expires: number | null; subscription: SubscriptionInfo }) {
  list.value = list.value.map((r) =>
    r.id === payload.id
      ? { ...r, expires: payload.expires ?? r.expires, subscription: payload.subscription }
      : r,
  )
}
async function loadQueues() {
  if (queuesLoading.value) return
  queuesLoading.value = true
  queuesError.value = ''
  try {
    queues.value = await get<QueueStatus>('queues')
  } catch (e) {
    queuesError.value = (e as Error).message || '实时队列查询失败'
  } finally {
    queuesLoading.value = false
  }
}
async function readExpiry() {
  const id = selectedOps.value
  if (!id || running.value) return
  running.value = true
  try {
    const res = await post<{ expires: number | null; subscription: SubscriptionInfo }>('expiry', { accountId: id })
    applySubUpdate({ id, expires: res.expires ?? null, subscription: res.subscription })
    feedback.value = '已更新订阅状态与宽限截止时间'
  } catch (e) {
    feedback.value = (e as Error).message
  } finally {
    running.value = false
  }
}
const dialog = computed({
  get: () => !!selected.value,
  set: (v) => {
    if (!v && !running.value) selectedOps.value = ''
  },
})
const disabled = (k: string) =>
  stale.value ||
  props.blocked ||
  running.value ||
  selected.value?.auth?.busy ||
  selected.value?.quality?.busy ||
  (k === 'quality' &&
    (!s.value?.sources[1] ||
      !!selected.value?.reason ||
      selected.value?.status !== 'normal' ||
      (five(selected.value) ?? 0) <= 0)) ||
  (k === 'auth' && !s.value?.sources[0]) ||
  (k === 'refresh' && !!selected.value?.reason)
</script>
<template>
  <div class="ops">
    <nav aria-label="运维页面">
      <button v-for="t in tabs" :key="t" :aria-current="tab === t ? 'page' : undefined" @click="tab = t">
        {{ t }}
      </button>
    </nav>
    <template v-if="tab !== '账号管理'">
      <div class="op-line header">
        <b>{{ tab }}</b
        ><button class="op-link" :disabled="updating" @click="update">
          <RefreshCw :size="14" :class="{ spin: updating }" />{{
            report?.at ? clock(report.at) + ' 北京时间' : '读取快照'
          }}
        </button>
      </div>
      <p v-if="problem || stale" class="op-warn">
        {{
          problem ||
          (!report?.at ? '等待后台首次采样，账号管理仍可使用。' : '数据已过期，当前显示历史快照，快捷操作已暂停。')
        }}
      </p>
      <p v-if="message" role="status">{{ message }}</p>
      <template v-if="report?.at && s">
        <template v-if="tab === '运维总览'">
          <div class="metrics">
            <button v-for="m in metrics" :key="m.key" class="metric op-panel" @click="emit('filter', m.key)">
              <div>
                <span>{{ m.title }}</span
                ><strong>{{ m.value ?? '未知' }}</strong
                ><small>{{ m.desc }}</small>
              </div>
              <span class="metric-icon" :class="'tone-' + m.tone"><component :is="m.icon" :size="19" /></span>
            </button>
          </div>
          <button class="op-row op-link" @click="tab = '到期日历'">
            宽限截止与重置卡 · 未来 24 小时 {{ dueSoon }} 项 <ChevronRight :size="15" />
          </button>
          <section class="op-panel" style="margin-bottom: 14px">
            <div class="op-line">
              <h3>实时排队与并发占用</h3>
              <button class="op-link" :disabled="queuesLoading" @click="loadQueues">
                <RefreshCw :size="14" :class="{ spin: queuesLoading }" />{{
                  queues ? '刷新 · ' + clock(queues.at) : '查询队列'
                }}
              </button>
            </div>
            <p v-if="queuesError" class="op-risk"><small>{{ queuesError }}</small></p>
            <p v-else-if="!queues"><small>按需调用 POST /api/admin/queues 读取有效账号的实时排队与租约占用。</small></p>
            <p v-else>
              普通池：等待 <b :class="{ 'op-risk': queues.ordinaryWaiting > 0 }">{{ queues.ordinaryWaiting }}</b> / 占用
              <b>{{ queues.ordinaryInFlight }}</b>　·　预留池：等待
              <b :class="{ 'op-risk': queues.reservedWaiting > 0 }">{{ queues.reservedWaiting }}</b> / 占用
              <b>{{ queues.reservedInFlight }}</b>
              <small v-if="queues.unknownCount" class="op-risk">　（{{ queues.unknownCount }} 个账号计数未知）</small>
              <small>　（统计 {{ queues.accountCount }} 个账号）</small>
            </p>
          </section>
          <div class="op-grid">
            <section v-for="k in [0, 1]" :key="k" class="op-panel">
              <div class="op-line">
                <h3><component :is="k ? CalendarDays : Clock3" :size="18" />{{ k ? '周限' : '5 小时' }}剩余额度</h3>
                <button class="op-link" @click="tab = '容量分析'">分析 <ChevronRight :size="15" /></button>
              </div>
              <strong class="op-total">{{ num(s.balance[k]) }}</strong> 个满额账号
              <span v-if="costOverall?.remaining[k] != null" class="op-usd"> ≈ {{ usd(costOverall.remaining[k]) }}</span>
              <span v-else-if="report.costSummary" class="op-usd muted"> · 估值待积累</span>
              <div class="op-bar">
                <div
                  :style="{
                    width: (s.eligible ? ((s.balance[k] ?? 0) * 100) / s.eligible : 0) + '%',
                    background: k ? 'var(--z-color-green-on-container)' : 'var(--z-color-blue-on-container)',
                  }"
                />
              </div>
              <div class="op-line">
                <span
                  >剔除确认降智后　<b>{{ num(s.adjusted[k]) }}</b><template v-if="costOverall?.adjusted[k] != null">（≈ {{ usd(costOverall.adjusted[k]) }}）</template></span
                ><small>预计消耗 {{ forecast?.points.length ? num(forecast.rate[k]) : '—' }} 个/h<template v-if="cardRateUsd(k)">（≈ {{ cardRateUsd(k) }}）</template></small>
              </div>
              <div v-if="costOverall?.projectedTotal[k] != null" class="op-line cost-foot">
                <small>
                  预计满额总额 ≈ {{ usd(costOverall.projectedTotal[k]) }}
                  <template v-if="(k ? costOverall.coveredWeekAccounts : costOverall.coveredFiveAccounts) < costOverall.eligibleAccounts">
                    （已覆盖 {{ k ? costOverall.coveredWeekAccounts : costOverall.coveredFiveAccounts }}/{{ costOverall.eligibleAccounts }} 个）
                  </template>
                </small>
                <small v-if="k && costOverall.currentUsdTotal != null">本周期已消耗 {{ usd(costOverall.currentUsdTotal) }}</small>
              </div>
            </section>
          </div>
          <CostSummaryCard compact :summary="report.costSummary" @open="tab = '容量分析'" />
          <div class="op-line foot">
            <small>两个窗口均有数据 {{ percent(s.coverage) }} · 套餐等权 · 未检测账号不视为已确认降智</small
            ><button class="op-link" @click="emit('filter', 'coverage')">缺失 {{ s.missing }} 个</button>
          </div>
        </template>
        <template v-if="tab === '容量分析' || tab === '运维总览'">
          <CostSummaryCard v-if="tab === '容量分析'" :summary="report.costSummary" />
          <Insights v-if="tab === '容量分析' && report.insights" :report="report" />
          <ForecastCard
            v-if="forecast"
            :forecast="forecast"
            :quality="s.sources[1]"
            :coverage="s.coverage"
            :stale="stale"
          />
          <section v-if="tab === '容量分析' && trend" class="op-panel">
            <h3>最近 24 小时余额</h3>
            <Trend v-if="trend.history.length > 1" :points="trend.history" />
            <p v-else>等待下一次采样</p>
            <p>
              近 24 小时已观测消耗　5h {{ num(trend.history.reduce((a, x) => a + (x.used?.[0] || 0), 0)) }} · 周限
              {{ num(trend.history.reduce((a, x) => a + (x.used?.[1] || 0), 0)) }}
            </p>
          </section>
        </template>
        <div :class="{ 'op-grid': tab === '运维总览' }">
          <section v-if="tab === '运维总览' || tab === '异常中心'" class="op-panel">
            <div class="op-line">
              <h3>当前告警</h3>
              <button v-if="tab === '运维总览'" class="op-link" @click="tab = '异常中心'">全部记录 ›</button>
            </div>
            <p v-if="!report.alerts.length">暂无告警</p>
            <button v-for="a in report.alerts" :key="a.kind" class="op-row" @click="jump(a.kind)">
              <span
                ><b :class="a.level > 1 ? 'op-risk' : ''">{{ ['恢复', '提示', '警告', '严重'][a.level] }}</b
                >　{{ labels[a.kind] }} {{ ['risk', 'capacity'].includes(a.kind) ? '' : '· ' + a.count }}</span
              ><small>{{ clock(a.at) }} ›</small>
            </button>
          </section>
          <section v-if="tab === '运维总览'" class="op-panel">
            <div class="op-line">
              <h3>即将恢复</h3>
              <button class="op-link" @click="tab = '恢复日历'">查看日历 ›</button>
            </div>
            <p v-if="!calendar.length">暂无已知恢复时间</p>
            <button v-for="e in calendar.slice(0, 4)" :key="e.id + e.k" class="op-row" @click="selectedOps = e.id">
              <span>{{ clock(e.at) }}　{{ e.k ? '周限' : '5h' }}</span
              ><small>{{ name(e.id) }} ›</small>
            </button>
          </section>
        </div>
        <Insights v-if="tab === '运维总览' && report.insights" :report="report" resources />
        <template v-if="tab === '到期日历' || tab === '恢复日历'">
          <div class="op-actions" style="margin-bottom: 14px">
            <ZButton :type="!past ? 'primary' : 'default'" @click="past = false">{{
              tab === '到期日历' ? '到期安排' : '恢复安排'
            }}</ZButton>
            <ZButton :type="past ? 'primary' : 'default'" @click="past = true">历史消耗</ZButton>
          </div>
          <UsageCalendar v-if="past" :now="time" :at="report.at" />
        </template>
        <ExpiryCalendar
          v-if="tab === '到期日历' && !past"
          :list="list"
          :rows="rows"
          :now="time"
          :name="name"
          :disabled="stale || updating"
          @open="selectedOps = $event"
          @updated="applySubUpdate"
        />
        <RecoveryCalendar
          v-if="tab === '恢复日历' && !past"
          :events="calendar"
          :now="time"
          :name="name"
          @open="selectedOps = $event"
        />
        <section v-if="tab === '异常中心'" class="op-panel">
          <div class="op-line">
            <h3>账号事件</h3>
            <select v-model="logMode" aria-label="记录类型">
              <option>全部事件</option>
              <option>合并同类事件</option>
              <option>操作审计</option>
            </select>
            <select v-model="day" aria-label="事件日期">
              <option v-for="i in 90" :key="i" :value="i - 1">
                {{ clock(time - (i - 1) * 86400000).slice(0, 5) }}
              </option>
            </select>
          </div>
          <p v-if="logMode === '操作审计'">
            <small>仅记录运维中心的手动快捷操作。提交成功不代表目标任务已完成。</small>
          </p>
          <p v-if="loadingLogs">正在加载事件…</p>
          <p v-else-if="!message && !shownLogs.length">当天暂无记录</p>
          <button v-for="(e, i) in shownLogs" :key="i" class="op-row" @click="selectedOps = e.id">
            <span
              >{{ clock(e.at) }} · {{ e.label
              }}<small v-if="e.ref" style="display: block; white-space: normal; overflow-wrap: anywhere"
                >请求 {{ e.ref }}</small
              ></span
            ><small>{{ name(e.id) }}</small>
          </button>
        </section>
      </template>
      <section v-if="tab === '设置' && config" class="op-panel">
        <h3>预警阈值</h3>
        <form @submit.prevent="save">
          <label v-for="v in settings" :key="v.k" class="op-row"
            >{{ v.title }}<input type="number" v-model.number="config.value[v.k]" :step="v.step" :min="v.step" required
          /></label>
          <label class="op-row"
            >同步至 Muse 只读服务<ZSwitch
              v-model="config.value.enabled"
              :disabled="!config.configured && !config.value.enabled"
          /></label>
          <p>
            {{ config.configured ? '写入配置就绪' : '请在宿主实例设置填写 monitorUrl 和独立敏感字段 monitorToken。' }}
            仅发送统计、告警和恢复信息。
          </p>
          <p>
            最近同步 {{ report?.synced ? clock(report.synced) : '暂无' }}
            {{ report?.retry ? '· 下次重试 ' + clock(report.retry) : '' }}
          </p>
          <ZButton type="primary" :loading="saving" @click.prevent="save">保存设置</ZButton>
        </form>
      </section>
      <div v-if="s && report?.at" class="op-sources">
        <span>周限管理 · {{ stale ? '数据过期' : '正常' }}</span
        ><span v-for="(label, k) in ['重新授权', '降智检测']" :key="label" :class="{ 'op-risk': !s.sources[k] }"
          >{{ label }} · {{ s.sources[k] ? '正常' : report.errors[k] + ' · 上次成功 ' + clock(report.ok[k]) }}</span
        ><span v-if="report.compact">历史明细超限，已保留汇总</span>
      </div>
    </template>
    <ZDialog
      v-model="dialog"
      title="账号健康档案"
      width="34rem"
      :close-on-click-modal="!running"
      :show-close="!running"
    >
      <div v-if="selected" class="ops op-detail">
        <h3>{{ name(selected.id) }}</h3>
        <p>
          {{ index.get(selected.id)?.account.plan_type }} · {{ selected.groups.join(' / ') || '未分组' }} ·
          {{ health(selected) }}
        </p>
        <div class="op-row">
          <span
            >宽限截止
            <b :class="{ 'op-risk': selected.subscription?.isDelinquent }">
              {{ selected.subscription?.graceEndsAt ? clock(selected.subscription.graceEndsAt) : '暂无' }}
            </b>
            <template v-if="selected.subscription?.isDelinquent === true"> · <b class="op-risk">付款逾期</b></template>
            <template v-else-if="selected.subscription?.isDelinquent === false"> · 付款正常</template>
          </span>
          <button class="op-link" :disabled="!!selected.reason || stale || running || updating" @click="readExpiry">
            查询订阅
          </button>
        </div>
        <small>
          本期结束 {{ selected.subscription?.expiresAt ? clock(selected.subscription.expiresAt) : selected.expires ? clock(selected.expires) : '未知' }}
          · 生效
          {{
            selected.subscription?.isActive === true
              ? '是'
              : selected.subscription?.isActive === false
                ? '否'
                : '未知'
          }}
          · 自动续费
          {{
            selected.subscription?.willRenew === true
              ? '是'
              : selected.subscription?.willRenew === false
                ? '否'
                : '未知'
          }}
          · 查询时间 {{ selected.subscription?.observedAt ? clock(selected.subscription.observedAt) : '未查询' }}
        </small>
        <div v-for="k in [0, 1]" :key="k" class="op-row">
          <b>{{ k ? '周限' : '5h' }} 剩余 {{ percent(k ? selected.raw[1] : five(selected)) }}</b
          ><small>{{ clock(selected.reset[k]) }} · {{ until(selected.reset[k]) }}</small>
        </div>
        <p>
          授权 · {{ auth(selected) }}　{{ clock(selected.auth?.at) }}　{{ statuses[selected.auth?.status || ''] }}
          {{ cycles[selected.auth?.cycle || ''] }}
          {{ selected.auth?.until ? '至 ' + clock(selected.auth.until) : '' }}
        </p>
        <p>
          检测 · {{ s?.sources[1] ? quality(selected) : '数据源不可用' }}　{{ selected.quality?.method }}
          {{ clock(selected.quality?.at) }}
        </p>
        <p>
          重置卡 · {{ index.get(selected.id)?.state.cards?.availableCount ?? '未查询' }}
          <small v-for="c in index.get(selected.id)?.state.cards?.credits" :key="c.id"
            >{{ c.expiresAt ? '到期 ' + clock(Date.parse(c.expiresAt)) : '' }} </small
          >　额度观测 {{ clock(selected.observed) }}
        </p>
        <p v-if="selected.cost">
          折算 USD · <b>{{ costLabel(selected.cost) }}</b>（{{ costWindowLabel(selected.cost.window) }}）
          <template v-if="selected.cost.status === 'partial'"> · 含 {{ selected.cost.unknownCount ?? 0 }} 条未计价</template>
          <template v-if="selected.cost.impliedWeekUsd != null"> · 推算满额周限 {{ usd(selected.cost.impliedWeekUsd) }}</template>
          <template v-if="selected.cost.requests != null"> · {{ selected.cost.requests }} 次请求</template>
        </p>
        <h3>最近 7 天事件</h3>
        <div class="op-log">
          <small v-if="!history.length">暂无记录</small>
          <p v-for="(e, i) in history" :key="i">{{ clock(e.at) }}　{{ e.label }}</p>
        </div>
        <p v-if="feedback" role="status">{{ feedback }}</p>
        <div v-if="action" class="op-warn">
          <b>确认{{ actions[action] }}？</b>
          <p>{{ hint[action] }}</p>
          <ZButton :disabled="running" @click="action = ''">取消</ZButton>
          <ZButton type="primary" :loading="running" :disabled="disabled(action)" @click="run">确认执行</ZButton>
        </div>
        <div v-else class="op-actions">
          <ZButton @click="dialog = false">关闭档案</ZButton
          ><ZButton
            v-for="(label, k) in actions"
            :key="k"
            :disabled="disabled(String(k))"
            @click="action = String(k)"
            >{{ label }}</ZButton
          >
        </div>
      </div>
    </ZDialog>
  </div>
</template>
