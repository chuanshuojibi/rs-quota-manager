<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ChevronLeft, ChevronRight } from '@lucide/vue'
import { clock, get, num } from './ops'
import { DAY, beijingDay } from './recovery'
type Daily = { day: number; usage: [number, number] | null; samples: number; at?: number | null }
const props = defineProps<{ now: number; at: number }>()
const today = computed(() => beijingDay(props.now))
const offset = ref(0)
const month = computed(() => {
  const date = new Date(today.value * DAY)
  const first = new Date(Date.UTC(date.getUTCFullYear(), date.getUTCMonth() + offset.value, 1))
  const year = first.getUTCFullYear(),
    m = first.getUTCMonth()
  const start = first.getTime() / DAY,
    end = Date.UTC(year, m + 1, 1) / DAY
  return { start, end, lead: (first.getUTCDay() + 6) % 7, title: year + ' 年 ' + (m + 1) + ' 月' }
})
const rows = ref<Daily[]>([]),
  busy = ref(false),
  error = ref(''),
  chosen = ref<number>(),
  retry = ref(0)
watch(
  [month, () => props.at, retry],
  async ([{ start, end }], _, cleanup) => {
    let live = true
    cleanup(() => {
      live = false
    })
    busy.value = true
    error.value = ''
    if (chosen.value != null && (chosen.value < start || chosen.value >= end)) chosen.value = undefined
    try {
      const r = await get<{ items: Daily[] }>('daily', 'start=' + start + '&count=' + (end - start))
      if (live) rows.value = r.items
    } catch (e) {
      if (live) {
        rows.value = []
        error.value = (e as Error).message
      }
    } finally {
      if (live) busy.value = false
    }
  },
  { immediate: true },
)
const observed = computed(() => rows.value.filter((r) => r.usage))
const stats = computed(() =>
  [0, 1].map((k) => {
    const amounts = observed.value.map((r) => r.usage![k])
    return { max: Math.max(0, ...amounts), sum: amounts.length ? amounts.reduce((a, b) => a + b, 0) : null }
  }),
)
const cells = computed(() => {
  const { start, end, lead } = month.value
  const records = new Map(rows.value.map((r) => [r.day, r]))
  return Array.from({ length: Math.ceil((lead + end - start) / 7) * 7 }, (_, i) => {
    const d = start - lead + i
    return {
      d,
      record: records.get(d),
      outside: d < start || d >= end,
      disabled: d < today.value - 179 || d > today.value,
    }
  })
})
const active = computed(() => chosen.value ?? observed.value.at(-1)?.day ?? Math.min(month.value.end - 1, today.value))
const selected = computed(() => rows.value.find((r) => r.day === active.value))
const heat = (v: number, k: number) => Math.round(5 + (24 * v) / (stats.value[k].max || 1)) + '%'
const stamp = (d: number) => new Date(d * DAY).toISOString().slice(5, 10)
const compact = (n: number) => (n >= 1000 ? (n / 1000).toFixed(1) + 'k' : n >= 100 ? n.toFixed(0) : n.toFixed(1))
</script>
<template>
  <section class="op-panel usage-calendar">
    <div class="op-line">
      <h3>{{ month.title }} · 每日消耗</h3>
      <div class="switch">
        <button aria-label="上个月" :disabled="month.start <= today - 179" @click="offset--">
          <ChevronLeft :size="16" />
        </button>
        <button :disabled="offset === 0" @click="offset = 0">本月</button>
        <button aria-label="下个月" :disabled="offset === 0" @click="offset++"><ChevronRight :size="16" /></button>
      </div>
    </div>
    <p v-if="busy" role="status">正在读取本月记录…</p>
    <p v-else-if="error" role="alert">{{ error }} <button class="op-link" @click="retry++">重试</button></p>
    <template v-else>
      <div class="summary">
        <b v-for="(s, k) in stats" :key="k" :class="'series' + k">{{ k ? '周限' : '5h' }} 合计 {{ num(s.sum) }}</b>
        <small>有消耗数据 {{ observed.length }} 天 · 按当月各窗口最大值分别着色</small>
      </div>
      <div class="days">
        <small v-for="w in '一二三四五六日'" :key="w">{{ w }}</small>
        <template v-for="c in cells" :key="c.d">
          <div v-if="c.outside" />
          <button
            v-else
            :disabled="c.disabled"
            :aria-pressed="active === c.d"
            :aria-label="
              stamp(c.d) +
              (c.record?.usage ? ' 5h ' + num(c.record.usage[0]) + ' 周限 ' + num(c.record.usage[1]) : ' 无记录')
            "
            @click="chosen = c.d"
          >
            <b>{{ c.d === today ? '今' : new Date(c.d * DAY).getUTCDate() }}</b>
            <template v-if="c.record?.usage">
              <span v-for="(v, k) in c.record.usage" :key="k" :class="'series' + k" :style="{ '--heat': heat(v, k) }">
                <em>{{ k ? '周限' : '5h' }}</em
                ><strong>{{ num(v) }}</strong
                ><i>{{ compact(v) }}</i>
              </span>
            </template>
            <small v-else-if="!c.disabled">{{ c.record ? '样本不足' : '无记录' }}</small>
          </button>
        </template>
      </div>
      <div class="summary" aria-live="polite">
        <b>{{ stamp(active) }} {{ active === today ? '今天' : '' }}</b>
        <template v-if="selected">
          <b class="series0">5h {{ num(selected.usage?.[0]) }}</b>
          <b class="series1">周限 {{ num(selected.usage?.[1]) }}</b>
          <small>{{ selected.samples }} 次采样 {{ selected.at ? '· 截至 ' + clock(selected.at).slice(-5) : '' }}</small>
        </template>
        <small v-else>无记录</small>
      </div>
      <small
        >北京时间 · 最近 180 天 · 单位为满额账号等值。蓝色为
        5h，绿色为周限。按采样结束日期累计，跨重置和缺测时段不补算。点选日期查看精确值。</small
      >
    </template>
  </section>
</template>
<style scoped>
.usage-calendar small {
  white-space: normal;
  overflow-wrap: anywhere;
}
.switch,
.summary {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}
.switch button {
  display: grid;
  place-items: center;
  padding: 0 10px;
  height: 34px;
}
.summary {
  margin: 16px 0;
  gap: 8px 20px;
}
.days {
  display: grid;
  grid-template-columns: repeat(7, minmax(0, 1fr));
  gap: 5px;
  text-align: center;
}
.days > small {
  padding: 6px;
}
.days button,
.switch button {
  border: 1px solid var(--line);
  background: transparent;
  border-radius: 10px;
}
.days button {
  min-height: 96px;
  display: flex;
  flex-direction: column;
  gap: 4px;
  padding: 7px;
  min-width: 0;
}
.days button:disabled {
  opacity: 0.33;
}
.days button[aria-pressed='true'],
.days button:enabled:hover,
.switch button:enabled:hover {
  border-color: var(--z-color-blue-on-container);
  background: color-mix(in srgb, var(--z-color-blue-on-container) 5%, transparent);
}
.days span {
  display: flex;
  align-items: center;
  justify-content: space-between;
  width: 100%;
  padding: 3px 6px;
  border-radius: 5px;
  background: color-mix(in srgb, currentColor var(--heat), transparent);
  font-size: 12px;
}
.days em,
.days i {
  font-style: normal;
}
.days i {
  display: none;
}
.series0 {
  color: var(--z-color-blue-on-container);
}
.series1 {
  color: var(--green);
}
@media (max-width: 900px) {
  .days span {
    justify-content: center;
  }
  .days em {
    display: none;
  }
  .days button {
    align-items: center;
    padding: 4px;
    min-height: 80px;
  }
}
@media (max-width: 620px) {
  .days {
    gap: 2px;
  }
  .days button {
    padding: 3px 1px;
    gap: 3px;
    min-height: 70px;
    border-radius: 6px;
  }
  .days small {
    font-size: 10px;
    padding: 0;
  }
  .days span {
    padding: 2px 0;
    font-size: 10px;
  }
  .days strong {
    display: none;
  }
  .days i {
    display: inline;
  }
  .summary {
    gap: 6px 12px;
  }
}
</style>
