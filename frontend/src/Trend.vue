<script setup lang="ts">
import { computed, ref, watch, onUnmounted } from 'vue'
import { clock, num, type Point } from './ops'
import { delta, describe, names, relative, smooth } from './forecast'
const props = defineProps<{ points: Point[]; threshold?: number | null; predictive?: boolean }>()
const points = computed(() => props.points)
const info = computed(() => (props.predictive ? describe(points.value, props.threshold) : null))
const focus = ref(-1)
const pin = defineModel<number>('pin', { default: -1 })
const cursor = ref(-1)
const active = computed(() => (pin.value >= 0 ? pin.value : cursor.value))
watch(pin, (i) => {
  if (i >= 0) cursor.value = -1
})
const color = (k: number) => (k ? 'var(--week)' : 'var(--five)')
const plot = ref<HTMLElement>()

const w = ref(600),
  h = ref(250)
const observer = new ResizeObserver(([entry]) => {
  w.value = entry.contentRect.width
  h.value = entry.contentRect.height
})
watch(plot, (el) => {
  observer.disconnect()
  if (el) observer.observe(el)
})
onUnmounted(() => observer.disconnect())
watch(points, () => {
  cursor.value = pin.value = -1
})
const narrow = computed(() => w.value < 660)
const top = computed(() => {
  const high = Math.max(1, props.threshold || 0, ...points.value.flatMap((p) => p.balance))
  const scale = Math.pow(10, Math.floor(Math.log10(high)))
  const step = scale * (high / scale > 4 ? 1 : 0.5)
  return Math.ceil(high / step) * step
})
const t0 = computed(() => points.value[0]?.at || 0)
const end = computed(() => points.value.at(-1)?.at || 0)
const span = computed(() => Math.max(1, end.value - t0.value))
const x = (i: number) => (w.value * (points.value[i].at - t0.value)) / span.value
const y = (v: number) => h.value * (1 - v / top.value)
const lines = computed(() => names.map((_, k) => smooth(points.value.map((p, i) => [x(i), y(p.balance[k])]))))
const ticks = computed(() => {
  if (points.value.length < 2) return [0]
  const count = Math.min(points.value.length - 1, narrow.value ? 4 : w.value < 1100 ? 12 : 24)
  // 历史快照可能间隔不均，给首尾标签留出空间。
  const last = points.value.length - 1
  const ids = [0]
  for (let j = 1; j < count; j++) {
    const i = Math.round((j * last) / count)
    if (x(i) - x(ids[ids.length - 1]) >= 35 && x(last) - x(i) >= 35) ids.push(i)
  }
  return [...ids, last]
})
const markers = computed(() =>
  names.map((_, k) => {
    const ids = new Set(ticks.value)
    if (props.predictive && info.value) ids.add(info.value.minima[k].i)
    return Array.from(ids)
  }),
)
const stamp = (at: number) =>
  narrow.value ? clock(at) : new Date(at + 28800000).toISOString().slice(0, 16).replace('T', ' ')
function scrub(e: PointerEvent) {
  const el = plot.value
  if (!el) return
  const b = el.getBoundingClientRect()
  const target = t0.value + (span.value * (e.clientX - b.left)) / b.width
  cursor.value = points.value.reduce(
    (best, p, i) => (Math.abs(p.at - target) < Math.abs(points.value[best].at - target) ? i : best),
    0,
  )
  pin.value = -1
}
const current = computed(() => points.value[active.value])
const detail = computed(() => {
  const p = current.value
  if (!p) return []
  const lines: string[] = []
  names.forEach((n, k) => {
    const gain = p.recovered?.[k] || 0
    const gap = info.value?.gaps[active.value]?.[k] || 0
    if (gain > 1e-7) lines.push(n + ' 恢复 +' + num(gain))
    if (gap > 0) lines.push(n + ' 本时段缺口 ' + num(gap))
  })
  return lines
})
function key(e: KeyboardEvent) {
  if (e.key === 'Escape') {
    pin.value = cursor.value = -1
    return
  }
  const i = (
    { ArrowRight: active.value + 1, ArrowLeft: active.value - 1, Home: 0, End: points.value.length - 1 } as Record<
      string,
      number
    >
  )[e.key]
  if (i != null) {
    e.preventDefault()
    cursor.value = Math.min(points.value.length - 1, Math.max(0, i))
    pin.value = -1
  }
}
</script>
<template>
  <div v-if="points.length" class="fc-chart">
    <div class="fc-tools">
      <button
        v-for="(n, k) in names"
        :key="n"
        :aria-pressed="focus === k"
        :style="{ '--series': color(k) }"
        @click="focus = focus === k ? -1 : k"
      >
        <i />{{ n }} 余额
      </button>
      <span v-if="threshold != null" class="fc-limit"><i />预警线 {{ threshold }} 个</span>
    </div>
    <div class="fc-mobile" aria-live="polite">
      <template v-if="current"
        >{{ clock(current.at) }} ({{ relative(current.at, t0) }}) · 5h {{ num(current.balance[0]) }} · 周限
        {{ num(current.balance[1]) }}
        <div v-if="detail.length">{{ detail.join(' · ') }}</div></template
      >
      <template v-else>轻触或滑动查看各时段余额</template>
    </div>
    <div
      ref="plot"
      class="graph fc-plot"
      role="slider"
      :aria-label="predictive ? '选择预测时间' : '选择历史时间'"
      tabindex="0"
      :aria-valuemin="0"
      :aria-valuemax="points.length - 1"
      :aria-valuenow="Math.max(0, active)"
      :aria-valuetext="
        current
          ? clock(current.at) + ' 5h ' + num(current.balance[0]) + ' 周限 ' + num(current.balance[1])
          : '当前'
      "
      @keydown="key"
      @pointermove="scrub"
      @pointerdown="scrub"
      @pointerleave="
        (e) => {
          if (e.pointerType === 'mouse') cursor = -1
        }
      "
      @pointercancel="cursor = -1"
    >
      <svg :viewBox="'0 0 ' + w + ' ' + h" aria-hidden="true">
        <path
          v-for="n in 5"
          :key="n"
          :d="'M0 ' + ((n - 1) * h) / 4 + 'h' + w"
          stroke="currentColor"
          :opacity="n === 5 ? 0.28 : 0.12"
        />
        <g v-for="i in ticks" :key="i">
          <path :d="'M' + x(i) + ' 0v' + h" stroke="currentColor" opacity=".12" />
          <text
            :transform="'translate(' + x(i) + ' ' + (h + 15) + ') rotate(-24)'"
            font-size="10.5"
            text-anchor="end"
            fill="var(--muted)"
          >
            {{ stamp(points[i].at) }}
          </text>
        </g>
        <text
          v-for="j in 5"
          :key="j"
          x="-9"
          :y="h - ((j - 1) * h) / 4 + 3"
          font-size="11"
          text-anchor="end"
          fill="var(--muted)"
        >
          {{ Number((((j - 1) * top) / 4).toFixed(2)) }}
        </text>
        <g v-if="info && predictive">
          <rect
            v-for="g in info.spans"
            :key="g.from"
            :x="x(g.from)"
            :width="x(g.to) - x(g.from)"
            y="0"
            :height="h"
            fill="var(--danger)"
            opacity=".1"
          />
        </g>
        <g v-for="(line, k) in lines" :key="k" :opacity="focus < 0 || focus === k ? 1 : 0.19">
          <path :d="line + 'L' + w + ' ' + h + 'H0Z'" :fill="color(k)" :opacity="k === 0 ? 0.1 : 0.055" />
          <path
            class="fc-curve"
            :d="line"
            :stroke="color(k)"
            stroke-width="2.4"
            fill="none"
            stroke-linejoin="round"
          />
          <circle
            v-for="i in markers[k]"
            :key="i"
            :cx="x(i)"
            :cy="y(points[i].balance[k])"
            :r="predictive && info?.minima[k].i === i ? 4 : 2.7"
            :stroke="color(k)"
            stroke-width="1.35"
            fill="var(--panel)"
          />
        </g>
        <g v-if="threshold != null" stroke="var(--limit)">
          <path :d="'M0 ' + y(threshold) + 'h' + w" stroke-dasharray="5 5" stroke-width="2" />
          <circle v-for="i in ticks" :key="i" :cx="x(i)" :cy="y(threshold)" r="2.4" fill="var(--panel)" />
        </g>
        <g v-if="current">
          <path :d="'M' + x(active) + ' 0v' + h" stroke="currentColor" opacity=".4" />
          <circle
            v-for="(v, k) in current.balance"
            :key="k"
            :cx="x(active)"
            :cy="y(v)"
            r="5"
            :fill="color(k)"
            stroke="var(--panel)"
            stroke-width="2"
          />
        </g>
      </svg>
      <div v-if="current" class="fc-tip" :style="{ left: x(active) + (x(active) > w / 2 ? -246 : 14) + 'px' }">
        <b>{{ clock(current.at) }} · {{ relative(current.at, t0) }}</b>
        <div v-for="(n, k) in names" :key="k">
          <span :style="{ color: color(k) }">{{ n }} {{ predictive ? '预测余额' : '历史余额' }}</span>
          {{ num(current.balance[k]) }}
          <small>({{ delta(current.balance[k] - points[0].balance[k]) }})</small>
        </div>
        <div v-for="d in detail" :key="d">{{ d }}</div>
      </div>
    </div>
  </div>
</template>
