<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { clock, type AccountOps } from './ops'
import { DAY, beijingDay } from './recovery'
import type { Row } from './types'
const props = defineProps<{ now: number; list: AccountOps[]; rows: Row[]; name: (id: string) => string }>()
defineEmits<{ open: [id: string] }>()
const from = computed(() => beijingDay(props.now))
const selected = ref<number>()
const mode = ref('全部')
const data = computed(() => {
  const days = new Map<number, { id: string; at: number; kind: string }[]>()
  let missing = 0,
    unknown = 0,
    soon = 0,
    cards = 0,
    subs = 0,
    unchecked = 0
  function add(id: string, at: number, kind: string) {
    const d = beijingDay(at)
    if (at <= props.now || d >= from.value + 30 || (mode.value !== '全部' && mode.value !== kind)) return
    if (at <= props.now + DAY) soon++
    if (kind === '订阅') subs++
    else cards++
    const items = days.get(d) ?? []
    items.push({ id, at, kind })
    days.set(d, items)
  }
  for (const a of props.list) {
    if (!a.expires) missing++
    else add(a.id, a.expires, '订阅')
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
  return { days, soon, missing, unknown, unchecked, cards, subs }
})
watch([mode, from], () => {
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
      subs: items.filter((x) => x.kind === '订阅').length,
      cards: items.filter((x) => x.kind === '重置卡').length,
    }
  })
})
const dateLabel = (d: number) => clock(d * DAY).slice(0, 5)
</script>
<template>
  <section class="op-panel expiry">
    <div class="op-line">
      <h3>未来 30 天到期日历</h3>
      <select v-model="mode" aria-label="到期类型">
        <option>全部</option>
        <option>订阅</option>
        <option>重置卡</option>
      </select>
    </div>
    <p>
      <b v-if="mode !== '重置卡'" class="sub-count">订阅 {{ data.subs }} 个　</b
      ><b v-if="mode !== '订阅'" class="card-count">重置卡 {{ data.cards }} 张　</b
      ><span :class="{ 'op-risk': data.soon }">24 小时内 {{ data.soon }} 项</span>
    </p>
    <div class="layout">
      <div class="month">
        <small v-for="w in '一二三四五六日'" :key="w">{{ w }}</small>
        <button
          v-for="c in grid"
          :key="c.d"
          :disabled="!c.inside"
          :aria-pressed="current === c.d"
          :aria-label="dateLabel(c.d) + ' 订阅 ' + c.subs + ' 重置卡 ' + c.cards"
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
          <span :class="e.kind === '订阅' ? 'sub-count' : 'card-count'">{{ clock(e.at).slice(-5) }}　{{ e.kind }}</span>
          <small>{{ name(e.id) }}</small>
        </button>
      </div>
    </div>
    <small
      >北京时间 · 只列尚未到期的已知记录。缺少到期日的订阅 {{ data.missing }} 个、重置卡 {{ data.unknown }} 张，另有
      {{ data.unchecked }} 个账号未获取库存。订阅到期后可能自动续费。</small
    >
  </section>
</template>
<style scoped>
.expiry small {
  white-space: normal;
  overflow-wrap: anywhere;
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
