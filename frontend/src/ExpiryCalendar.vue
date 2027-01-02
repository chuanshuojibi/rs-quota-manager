<script setup lang="ts">
import { computed, onUnmounted, ref, watch } from 'vue'
import { clock, post, type AccountOps, type SubscriptionInfo } from './ops'
import { DAY, beijingDay } from './recovery'
import type { Row } from './types'
const props = defineProps<{
  now: number
  list: AccountOps[]
  rows: Row[]
  name: (id: string) => string
  disabled?: boolean
}>()
const emit = defineEmits<{
  open: [id: string]
  updated: [payload: { id: string; expires: number | null; subscription: SubscriptionInfo }]
}>()
const from = computed(() => beijingDay(props.now))
const selected = ref<number>()
const mode = ref('全部')
const subField = ref<'grace' | 'expires'>('grace')
const querying = ref(false)
const progress = ref({ done: 0, total: 0, failed: 0 })
const queryNote = ref('')
let cancelled = false
function stopQuery() {
  cancelled = true
}
onUnmounted(() => {
  cancelled = true
})
const data = computed(() => {
  const days = new Map<
    number,
    { id: string; at: number; kind: string; observedAt?: number | null; delinquent?: boolean | null }[]
  >()
  let missingGrace = 0,
    missingSubDate = 0,
    uncheckedSub = 0,
    delinquent = 0,
    pastGrace = 0,
    unknown = 0,
    soon = 0,
    cards = 0,
    subs = 0,
    periodEnds = 0,
    unchecked = 0
  function add(
    id: string,
    at: number,
    kind: string,
    extra?: { observedAt?: number | null; delinquent?: boolean | null },
  ) {
    const d = beijingDay(at)
    if (at <= props.now || d >= from.value + 30 || (mode.value !== '全部' && mode.value !== kind)) return
    if (at <= props.now + DAY) soon++
    if (kind === '宽限截止') subs++
    else if (kind === '本期结束') periodEnds++
    else cards++
    const items = days.get(d) ?? []
    items.push({ id, at, kind, ...extra })
    days.set(d, items)
  }
  for (const a of props.list) {
    const sub = a.subscription
    if (sub?.isDelinquent === true) delinquent++
    if (!sub?.observedAt) {
      if (!a.reason) uncheckedSub++
      continue
    }
    if (!sub.graceEndsAt && !a.reason) missingGrace++
    if (sub.graceEndsAt) {
      if (sub.graceEndsAt <= props.now) {
        pastGrace++
        continue
      }
      add(a.id, sub.graceEndsAt, '宽限截止', {
        observedAt: sub.observedAt,
        delinquent: sub.isDelinquent,
      })
    } else if (subField.value === 'expires') {
      const endAt = sub.expiresAt ?? a.expires ?? null
      if (!endAt) {
        if (!a.reason) missingSubDate++
        continue
      }
      if (endAt <= props.now) continue
      add(a.id, endAt, '本期结束', {
        observedAt: sub.observedAt,
        delinquent: sub.isDelinquent,
      })
    }
  }
  for (const row of props.rows) {
    const inventory = row.state.cards
    if (!inventory) {
      unchecked++
      continue
    }
    const available = inventory.credits.filter((c) => c.status === 'available')
    unknown += Math.max(0, inventory.availableCount - available.length)
    for (const c of available) {
      const at = Date.parse(c.expiresAt ?? '')
      if (!Number.isFinite(at)) unknown++
      else add(row.account.account_id, at, '重置卡')
    }
  }
  for (const items of days.values()) items.sort((a, b) => a.at - b.at)
  return { days, soon, missingGrace, missingSubDate, uncheckedSub, delinquent, pastGrace, unknown, unchecked, cards, subs, periodEnds }
})
const eligibleIds = computed(() => props.list.filter((a) => !a.reason).map((a) => a.id))
async function queryAll(onlyMissing: boolean) {
  if (querying.value || props.disabled) return
  const targets = onlyMissing
    ? props.list.filter((a) => !a.reason && !a.subscription?.observedAt).map((a) => a.id)
    : eligibleIds.value
  if (!targets.length) {
    queryNote.value = '没有待查询的账号'
    return
  }
  cancelled = false
  querying.value = true
  queryNote.value = ''
  progress.value = { done: 0, total: targets.length, failed: 0 }
  for (const id of targets) {
    if (cancelled) break
    try {
      const res = await post<{ expires: number | null; subscription: SubscriptionInfo }>('expiry', { accountId: id })
      emit('updated', { id, expires: res.expires ?? null, subscription: res.subscription })
    } catch {
      progress.value.failed++
    } finally {
      progress.value.done++
    }
  }
  querying.value = false
  queryNote.value = cancelled
    ? `已停止（${progress.value.done}/${progress.value.total}，失败 ${progress.value.failed}）`
    : `查询完成（成功 ${progress.value.done - progress.value.failed}，失败 ${progress.value.failed}）`
}
watch([mode, subField, from], () => {
  if (subField.value === 'grace' && mode.value === '本期结束') mode.value = '全部'
  selected.value = undefined
})
const chosen = computed(() => selected.value ?? Math.min(...data.value.days.keys(), from.value + 30))
const current = computed(() => (chosen.value === from.value + 30 ? from.value : chosen.value))
const grid = computed(() => {
  const start = from.value - ((new Date(from.value * DAY).getUTCDay() + 6) % 7)
  return Array.from({ length: Math.ceil((from.value + 30 - start) / 7) * 7 }, (_, i) => {
    const d = start + i,
      date = new Date(d * DAY),
      items = data.value.days.get(d) ?? []
    return {
      d,
      inside: d >= from.value && d < from.value + 30,
      label: date.getUTCDate() === 1 ? date.getUTCMonth() + 1 + '/1' : date.getUTCDate(),
      subs: items.filter((x) => x.kind === '宽限截止' || x.kind === '本期结束').length,
      cards: items.filter((x) => x.kind === '重置卡').length,
    }
  })
})
const dateLabel = (d: number) => clock(d * DAY).slice(0, 5)
</script>
<template>
  <section class="op-panel expiry">
    <div class="op-line expiry-head">
      <h3>未来 30 天到期日历</h3>
      <div class="expiry-tools">
        <button
          v-if="!querying"
          class="op-link"
          :disabled="disabled || !eligibleIds.length"
          @click="queryAll(data.uncheckedSub > 0)"
        >
          {{ data.uncheckedSub > 0 ? `查询未查账号（${data.uncheckedSub}）` : `刷新全部宽限期（${eligibleIds.length}）` }}
        </button>
        <button v-else class="op-link op-risk" @click="stopQuery">
          停止（{{ progress.done }}/{{ progress.total }}）
        </button>
        <select v-model="subField" aria-label="订阅日期口径">
          <option value="grace">仅宽限截止（graceEndsAt）</option>
          <option value="expires">含本期结束（expiresAt）</option>
        </select>
        <select v-model="mode" aria-label="到期类型">
          <option>全部</option>
          <option>宽限截止</option>
          <option v-if="subField === 'expires'">本期结束</option>
          <option>重置卡</option>
        </select>
      </div>
    </div>
    <p v-if="queryNote"><small>{{ queryNote }}</small></p>
    <p>
      <b v-if="mode === '全部' || mode === '宽限截止'" class="sub-count">宽限截止 {{ data.subs }} 个　</b
      ><b v-if="subField === 'expires' && (mode === '全部' || mode === '本期结束')" class="period-count">本期结束 {{ data.periodEnds }} 个　</b
      ><b v-if="mode === '全部' || mode === '重置卡'" class="card-count">重置卡 {{ data.cards }} 张　</b
      ><span :class="{ 'op-risk': data.soon }">24 小时内 {{ data.soon }} 项</span>
      <span v-if="data.delinquent" class="op-risk">　逾期 {{ data.delinquent }} 个</span>
      <span v-if="data.pastGrace" class="op-risk">　已过宽限期 {{ data.pastGrace }} 个</span>
    </p>
    <div class="layout">
      <div class="month">
        <small v-for="w in '一二三四五六日'" :key="w">{{ w }}</small>
        <button
          v-for="c in grid"
          :key="c.d"
          :disabled="!c.inside"
          :aria-pressed="current === c.d"
          :aria-label="dateLabel(c.d) + ' 宽限截止 ' + c.subs + ' 重置卡 ' + c.cards"
          @click="selected = c.d"
        >
          <b>{{ c.d === from ? '今' : c.label }}</b>
          <span
            ><i v-if="c.subs" class="sub-count">{{ c.subs }}</i
            ><i v-if="c.cards" class="card-count">{{ c.cards }}</i></span
          >
        </button>
      </div>
      <div class="agenda">
        <h3>{{ dateLabel(current) }} · 到期明细</h3>
        <p v-if="!data.days.has(current)">当天暂无已知到期项</p>
        <button v-for="(e, i) in data.days.get(current)" :key="i" class="op-row" @click="$emit('open', e.id)">
          <span :class="e.kind === '宽限截止' ? 'sub-count' : e.kind === '本期结束' ? 'period-count' : 'card-count'">
            {{ clock(e.at).slice(-5) }}　{{ e.kind }}
            <b v-if="e.delinquent" class="op-risk"> · 逾期</b>
          </span>
          <small>{{ name(e.id) }}</small>
          <small v-if="e.observedAt" class="observed">查询于 {{ clock(e.observedAt) }}</small>
        </button>
      </div>
    </div>
    <small v-if="subField === 'grace'"
      >北京时间 · 当前口径仅按宽限截止时间（graceEndsAt）展示，可切换至「含本期结束（expiresAt）」查看正常账号到期日。未查询订阅
      {{ data.uncheckedSub }} 个、已查询但无宽限截止时间 {{ data.missingGrace }} 个；缺少到期日的重置卡
      {{ data.unknown }} 张，另有 {{ data.unchecked }} 个账号未获取库存。</small
    >
    <small v-else
      >北京时间 · 优先显示宽限截止时间（graceEndsAt），无宽限期时回退显示本期结束时间（expiresAt）。未查询订阅
      {{ data.uncheckedSub }} 个、已查询但无宽限截止 {{ data.missingGrace }} 个、无任何订阅日期 {{ data.missingSubDate }} 个；缺少到期日的重置卡
      {{ data.unknown }} 张，另有 {{ data.unchecked }} 个账号未获取库存。</small
    >
  </section>
</template>
<style scoped>
.expiry small {
  white-space: normal;
  overflow-wrap: anywhere;
}
.expiry-head {
  flex-wrap: wrap;
  gap: 8px;
}
.expiry-tools {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}
.observed {
  opacity: 0.72;
}
.layout {
  display: grid;
  grid-template-columns: 1.6fr 1fr;
  gap: 24px;
  margin: 18px 0;
}
.month {
  display: grid;
  grid-template-columns: repeat(7, minmax(0, 1fr));
  text-align: center;
  gap: 4px;
}
.month button {
  background: transparent;
  border: 1px solid var(--line);
  border-radius: 9px;
  padding: 6px 0;
  min-height: 62px;
}
.month button:disabled {
  opacity: 0.28;
}
.month button[aria-pressed='true'],
.month button:hover:enabled {
  background: var(--z-color-blue-container-strong);
  border-color: var(--z-color-blue-on-container);
}
.month span {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  gap: 3px;
  min-height: 19px;
}
.month i {
  font: 600 12px/18px system-ui;
  border-bottom: 2px solid;
  min-width: 14px;
}
.expiry .sub-count {
  color: var(--z-color-blue-on-container);
}
.expiry .period-count {
  color: var(--z-color-warning-text, #b45309);
}
.expiry .card-count {
  color: var(--green);
}
.agenda {
  min-width: 0;
  max-height: 360px;
  overflow: auto;
}
.agenda .op-row {
  display: grid;
  gap: 4px;
  justify-content: stretch;
  overflow-wrap: anywhere;
}
@media (max-width: 840px) {
  .layout {
    grid-template-columns: 1fr;
  }
  .month {
    gap: 2px;
  }
  .month button {
    min-height: 52px;
  }
  .month i {
    font-size: 10px;
    min-width: 10px;
  }
}
</style>
