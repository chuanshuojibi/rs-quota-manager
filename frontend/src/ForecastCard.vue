<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { CircleHelp, TriangleAlert, CheckCircle2, Timer } from '@lucide/vue'
import { num, type Trend as TrendData } from './ops'
import Trend from './Trend.vue'
import { delta, describe, moment, names, relative } from './forecast'
import './forecast.css'
const props = defineProps<{
  forecast: TrendData['forecast']
  quality: boolean
  coverage: number
  stale: boolean
}>()
const points = computed(() => props.forecast.points)
const info = computed(() => describe(points.value, props.forecast.threshold))
const labels = { good: '容量充裕', tight: '余量偏紧', gap: '预计出现缺口', unknown: '待更新' }
const selectedSeries = ref(-1),
  help = ref(false)
const color = (k: number) => (k ? 'var(--week)' : 'var(--five)')
const modeLabel = computed(() => {
  const mode = props.forecast.mode
  if (mode === 'diurnal') return '昼夜画像'
  if (mode === 'partial') return '同期 ' + (props.forecast.coveredHours ?? 0) + '/24h'
  if (props.forecast.hours < 2) return '样本偏短'
  return '缺历史同期'
})
const modeDetail = computed(() => {
  const scale = props.forecast.dayScale
  const ratio = scale?.length === 2 ? '（当日倍率 5h ×' + num(scale[0]) + ' / 周限 ×' + num(scale[1]) + '）' : ''
  if (props.forecast.mode === 'diurnal') {
    return (
      '按北京时间各小时近 14 天历史同期加权中位数估算（样本充足时区分工作日/周末）' +
      ratio +
      '，近 2 小时平滑衔接当前速率。'
    )
  }
  if (props.forecast.mode === 'partial') {
    return (
      '已有 ' +
      (props.forecast.coveredHours ?? 0) +
      '/24 个未来小时具备历史同期数据，其余时段暂按近期速率回退' +
      ratio +
      '。'
    )
  }
  return '暂无历史同期数据，暂按近 1 小时与 6 小时速率估算，尚未计入早晚昼夜差异。满 24 小时后自动切入昼夜画像。'
})
const pin = computed(() => info.value?.minima[selectedSeries.value]?.i ?? -1)
watch(points, () => {
  selectedSeries.value = -1
})
</script>
<template>
  <section class="op-panel forecast" :class="stale ? 'unknown' : info?.state || 'unknown'">
    <header>
      <h3>未来 24 小时容量预测</h3>
      <span class="fc-state"
        ><component
          :is="stale || !info ? Timer : info.state === 'good' ? CheckCircle2 : TriangleAlert"
          :size="14"
        />{{ stale ? '快照过期' : info ? labels[info.state] : '采集中' }}</span
      >
      <div class="fc-meta">
        <span v-if="info" :class="{ short: forecast.mode !== 'diurnal' }">{{ modeLabel }}</span>
        有效历史 {{ num(forecast.hours) }} 小时
        <button aria-label="预测口径" :aria-expanded="help" @click="help = !help" @keydown.esc="help = false">
          <CircleHelp :size="15" />
        </button>
        <div class="fc-help" :class="{ open: help }">
          {{ modeDetail }}只计算已知的恢复时间。周限耗尽时 5h 可用量为零。预警线取本次采样时设置的预测预警值。
        </div>
      </div>
    </header>
    <template v-if="info">
      <p class="fc-summary">{{ stale ? '数据已过期，以下为上一次预测。' : info.conclusion }}</p>
      <div class="fc-slots">
        <button
          v-for="m in info.minima"
          :key="m.k"
          class="fc-min"
          :aria-pressed="selectedSeries === m.k"
          @click="selectedSeries = selectedSeries === m.k ? -1 : m.k"
          :style="{ '--series': color(m.k) }"
        >
          <span
            ><i />{{ m.name }} 最低预测
            <em v-if="m.k === info.bottleneck && m.value !== info.minima[1 - m.k].value">瓶颈</em></span
          >
          <strong>{{ num(m.value) }} <small>个</small></strong>
          <small
            >{{ moment(m.at, info.start) }} · {{ relative(m.at, info.start) }}
            <span class="fc-change">　较当前 {{ delta(m.change) }}</span></small
          >
        </button>
        <div class="fc-gap">
          <span>累计需求缺口</span>
          <strong
            ><span v-for="(v, k) in info.totals" :key="k" :class="{ shortfall: v > 0 }"
              ><small>{{ names[k] }}</small> {{ num(v) }}</span
            ></strong
          >
          <small>{{
            info.duration ? info.spans.length + ' 段 · 合计 ' + info.duration + ' 分钟' : '按当前速率未预测到缺口'
          }}</small>
        </div>
      </div>
      <Trend
        :pin="pin"
        @update:pin="selectedSeries = -1"
        :points="points"
        :threshold="forecast.threshold"
        predictive
      />
      <footer>
        <small
          >{{ !quality ? '质量数据不可用，按原额度估算。' : ''
          }}{{ coverage < 1 ? '部分账号缺少快照。' : '' }}单位为满额账号等值，按 15
          分钟推算。红色区间表示预计需求缺口。</small
        >
      </footer>
    </template>
    <p v-else class="op-warn">
      {{ coverage < 0.9 ? '数据覆盖不足 90%，暂停预测。' : '正在积累连续快照，满 1 小时后显示初步预测。' }}
    </p>
  </section>
</template>
