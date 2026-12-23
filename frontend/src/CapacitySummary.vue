<script setup lang="ts">
import { computed } from 'vue'
import { Clock3, CalendarDays } from '@lucide/vue'
import { ZCard } from '@codex-proxy/ui/card'
import type { readCapacity } from './capacity'

const props = defineProps<{ data: Awaited<ReturnType<typeof readCapacity>> | null; failed: boolean }>()
const windows = computed(() => [
  { label: '5 小时剩余', value: props.data?.five, icon: Clock3, tone: 'tone-blue' },
  { label: '周限剩余', value: props.data?.week, icon: CalendarDays, tone: 'tone-green' },
])
const format = new Intl.NumberFormat('zh-CN', { minimumFractionDigits: 2, maximumFractionDigits: 2 })
</script>

<template>
  <ZCard padding="none" class="capacity">
    <section aria-label="订阅剩余额度" role="status">
      <header><strong>订阅剩余额度</strong><span>{{ failed ? '读取失败，请刷新快照' : data ? '正常订阅账号 ' + data.eligible + ' 个' : '正在读取快照…' }}</span></header>
      <div class="capacity-grid">
        <div v-for="item in windows" :key="item.label" class="capacity-window">
          <span class="metric-icon" :class="item.tone"><component :is="item.icon" :size="18" /></span>
          <div>
            <span>{{ item.label }}</span>
            <div class="capacity-value"><b>{{ item.value && (item.value.known || !data?.eligible) ? format.format(item.value.sum / 100) : '—' }}</b> 个满额账号</div>
            <small class="partial" v-if="data && item.value && item.value.known < data.eligible">已统计 {{ item.value.known }}/{{ data.eligible }} 个 · 缺少 {{ data.eligible - item.value.known }} 个</small>
            <small v-else-if="item.value">已统计 {{ item.value.known }} 个账号</small>
          </div>
        </div>
      </div>
      <footer>按宿主快照分别汇总，剩余 100% 折合 1 个满额账号。不同套餐等权，不受列表筛选影响。</footer>
    </section>
  </ZCard>
</template>

<style scoped>
.capacity { margin-bottom: 16px; }
section { padding: 14px 18px; font-size: 13px; }
header, .capacity-window { display: flex; align-items: center; gap: 12px; }
header { justify-content: space-between; flex-wrap: wrap; gap: 4px; }
header strong { font-size: 15px; }
header span, footer, .capacity-window { color: var(--z-color-text-secondary); }
.capacity-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 12px; margin: 14px 0 10px; }
.capacity-value { font-size: 12px; margin-top: 3px; }
.capacity-value b { color: var(--z-color-text); font-variant-numeric: tabular-nums; font-size: 25px; margin-right: 4px; }
.capacity-window { align-items: flex-start; }
.metric-icon { margin-top: 6px; }
small { display: block; margin-top: 4px; color: var(--z-color-text-secondary); }
small.partial { color: var(--z-color-warning-on-container); }
footer { font-size: 12px; line-height: 1.6; }
@media (max-width: 600px) {
  section { padding: 12px; }
  .metric-icon { display: none; }
  .capacity-value b { display: block; font-size: 22px; }
}
</style>
