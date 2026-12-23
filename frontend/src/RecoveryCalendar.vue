<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { CalendarDays, ChevronRight, CalendarCheck2 } from '@lucide/vue'
import { clock, num } from './ops'
import { heatLevel, calendarDays, DAY, type Recovery } from './recovery'
import './recovery.css'

const props = defineProps<{ events: Recovery[]; now: number; name: (id: string) => string }>()
defineEmits<{ open: [id: string] }>()
const weekdays = '一二三四五六日'.split('')
const labels = ['5h', '周限', '全部']
const filter = ref(2)
const picked = ref<number>()
const grid = ref<HTMLElement>()
const totals = computed(() => labels.map((_, k) => props.events.filter((e) => k === 2 || e.k === k).length))
const days = computed(() =>
  calendarDays(
    props.events.filter((e) => filter.value === 2 || e.k === filter.value),
    props.now,
  ),
)
const today = computed(() => days.value.find((d) => d.today)!)
const selected = computed(() => days.value.find((d) => d.enabled && d.key === picked.value) ?? today.value)
const next = computed(
  () =>
    days.value.find((d) => d.items.length && d.key > selected.value.key) ?? days.value.find((d) => d.items.length),
)
const end = computed(() => days.value.find((d) => d.key === today.value.key + 7)!)
const title = computed(() => {
  const a = today.value,
    b = end.value
  return (
    a.year +
    '年' +
    a.month +
    '月' +
    (a.month === b.month ? '' : ' – ' + (a.year === b.year ? '' : b.year + '年') + b.month + '月')
  )
})
const metric = computed(() => (filter.value === 0 ? 0 : 1))
const peak = computed(() => Math.max(0, ...days.value.map((d) => d.gains[metric.value].value ?? 0)))
const intensity = (level: number) => ({ '--shade': (level > 0 ? 5 + 34 * level ** 1.7 : 0) + '%' })
const limit = ref(12)
watch([filter, () => selected.value.key], () => {
  limit.value = 12
})
const plus = (gain: number | null) => (gain == null ? '未知' : '+' + num(gain))
function navigate(e: KeyboardEvent, key: number) {
  const offset = ({ ArrowRight: 1, ArrowLeft: -1, ArrowUp: -7, ArrowDown: 7 } as Record<string, number>)[e.key]
  if (!offset) return
  e.preventDefault()
  const target = days.value.find((d) => d.enabled && d.key === key + offset)
  if (target) {
    picked.value = target.key
    grid.value?.querySelector<HTMLButtonElement>('[data-day="' + target.key + '"]')?.focus()
  }
}
</script>
<template>
  <div class="rc">
    <section class="op-panel rc-main">
      <div class="rc-head">
        <h3><CalendarDays :size="19" />{{ title }}</h3>
        <div class="rc-toggle" role="group" aria-label="恢复窗口">
          <button
            v-for="k in [2, 1, 0]"
            :key="k"
            :class="'rc-k' + k"
            :aria-pressed="filter === k"
            @click="filter = k"
          >
            <i v-if="k !== 2" />{{ labels[k] }} <b>{{ totals[k] }}</b>
          </button>
        </div>
      </div>
      <div class="rc-range">
        <span>{{ clock(now) }} – {{ clock(now + 7 * DAY) }} · 北京时间</span
        ><button v-if="!selected.today" @click="picked = undefined">回到今天</button>
      </div>
      <div ref="grid" class="rc-grid" :class="'rc-k' + metric" role="group" aria-label="未来七天恢复日历">
        <span v-for="w in weekdays" :key="w">周{{ w }}</span>
        <button
          v-for="d in days"
          :key="d.key"
          :data-day="d.key"
          :data-heat="heatLevel(d.gains[metric].value, peak)"
          :style="intensity(heatLevel(d.gains[metric].value, peak))"
          :disabled="!d.enabled"
          :aria-current="d.today ? 'date' : undefined"
          :aria-pressed="d.key === selected.key"
          :aria-label="
            d.month +
            '月' +
            d.day +
            '日 周' +
            weekdays[d.weekday] +
            (d.enabled ? '，周限 ' + d.counts[1] + '，5h ' + d.counts[0] : '，范围外')
          "
          @click="picked = d.key"
          @keydown="navigate($event, d.key)"
        >
          <span class="rc-date"
            ><b>{{ d.day === 1 ? d.month + '/' : '' }}{{ d.day }}</b
            ><small v-if="d.today">今天</small><small v-else-if="d === end">截止</small></span
          >
          <span v-if="d.enabled" class="rc-bands">
            <template v-for="k in [1, 0]" :key="k">
              <span v-if="d.counts[k]" :class="'rc-k' + k"
                ><i /><span>{{ labels[k] }}</span
                ><b>{{ d.counts[k] }}</b></span
              >
            </template>
            <small v-if="!d.items.length">暂无恢复</small>
          </span>
          <small v-if="d.counts[metric]" class="rc-gain"
            >{{ labels[metric] }} {{ plus(d.gains[metric].value) }}{{ d.gains[metric].missing ? '*' : '' }}</small
          >
        </button>
      </div>
      <div class="rc-legend" :class="'rc-k' + metric">
        <span>{{ labels[metric] }}预计增量</span>
        <template v-if="peak > 0"
          >低 <i v-for="n in 5" :key="n" :style="intensity((n - 1) / 4 || 0.01)" /> 高 · 最高
          {{ plus(peak) }}</template
        ><template v-else>暂无已知增量</template>
      </div>
      <div class="rc-foot">
        <span v-if="days.some((d) => d.gains[metric].missing)">* 仅统计已知增量。 </span>
        未来 168 小时内的已知窗口 · 增量按当前用量折算为满额账号，周限耗尽期间的 5h 重置不计入增量。
      </div>
    </section>
    <section class="op-panel rc-side">
      <div class="rc-head" aria-live="polite">
        <h3>{{ selected.month }}月{{ selected.day }}日　周{{ weekdays[selected.weekday] }}</h3>
        <small
          >{{
            selected.today
              ? clock(now).slice(-5) + ' – 24:00'
              : selected === end
                ? '00:00 – ' + clock(now).slice(-5)
                : '全天'
          }}
          · {{ selected.items.length }} 次</small
        >
      </div>
      <div class="rc-stats">
        <div v-for="k in [1, 0].filter((n) => filter === 2 || filter === n)" :key="k" :class="'rc-k' + k">
          <span>{{ labels[k] }} 预计增量</span><strong>{{ plus(selected.gains[k].value) }}</strong
          ><span v-if="selected.gains[k].missing">{{ selected.gains[k].missing }} 个未知，未计入</span>
        </div>
      </div>
      <div v-if="selected.items.length" :key="selected.key + '-' + filter" class="rc-list">
        <button
          v-for="e in selected.items.slice(0, limit)"
          :key="e.id + ':' + e.k"
          :title="'查看账号档案 · ' + name(e.id)"
          @click="$emit('open', e.id)"
        >
          <time>{{ clock(e.at).slice(-5) }}</time
          ><span :class="'rc-k' + e.k">{{ labels[e.k] }}</span
          ><strong v-if="!e.blocked">{{ plus(e.gain) }}</strong
          ><em v-else>周限耗尽</em> <small>{{ name(e.id) }}</small
          ><ChevronRight :size="15" />
        </button>
        <button class="rc-more" v-if="selected.items.length > limit" @click="limit += 24">
          加载更多（剩余 {{ selected.items.length - limit }} 条）
        </button>
      </div>
      <div v-if="!selected.items.length" class="rc-empty">
        <CalendarCheck2 :size="28" />当天暂无{{ filter === 2 ? '' : labels[filter] }}恢复
        <button v-if="next" @click="picked = next.key">查看 {{ next.month }}月{{ next.day }}日</button
        ><button v-else-if="filter !== 2" @click="filter = 2">切回全部</button>
      </div>
    </section>
  </div>
</template>
