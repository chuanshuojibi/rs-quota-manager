<script setup lang="ts">
import { computed } from 'vue'
import { ChevronRight, DollarSign } from '@lucide/vue'
import { costWindowLabel, usd, type CostSummary, type PlanCostStats } from './ops'
const props = defineProps<{ summary?: CostSummary | null; compact?: boolean }>()
const emit = defineEmits<{ open: [] }>()
const overall = computed(() => props.summary?.overall)
const plans = computed(() => props.summary?.plans ?? [])
const hasData = computed(() => !!overall.value && plans.value.length > 0)
const planLabel = (p: string) =>
  ({ plus: 'Plus', pro: 'Pro', prolite: 'Pro Lite', promax: 'Pro Max', team: 'Team', business: 'Business', go: 'Go', enterprise: 'Enterprise' })[p] || p.toUpperCase()
const excludedSummary = (p: PlanCostStats) => {
  const e = p.excluded
  const parts: string[] = []
  if (e.lowUsage) parts.push(`低消耗(<10%) ${e.lowUsage}`)
  if (e.partial) parts.push(`含未计价 ${e.partial}`)
  if (e.unknown) parts.push(`无计价 ${e.unknown}`)
  if (e.nonWeekly) parts.push(`非周限 ${e.nonWeekly}`)
  if (e.expiredWindow) parts.push(`已过期 ${e.expiredWindow}`)
  if (e.excludedAccount) parts.push(`停用/异常 ${e.excludedAccount}`)
  return parts.join(' · ')
}
</script>
<template>
  <button v-if="compact && hasData" class="op-row op-link cost-strip" @click="emit('open')">
    <span class="cost-strip-main">
      <DollarSign :size="15" />
      <span>
        等价 API 估值：周限预计总额
        <b>{{ overall?.projectedTotal[1] != null ? usd(overall.projectedTotal[1]) : '待积累' }}</b>
        · 当前已消耗
        <b>{{ overall?.currentUsdTotal != null ? usd(overall.currentUsdTotal) : '未知' }}</b>
        <small v-if="overall?.partialAccounts">（含 {{ overall.partialAccounts }} 个部分未计价）</small>
      </span>
    </span>
    <span class="cost-strip-more">按套餐明细 <ChevronRight :size="15" /></span>
  </button>
  <section v-else-if="!compact" class="op-panel cost-card">
    <div class="op-line">
      <h3><DollarSign :size="18" />等价 USD 估值与订阅均值</h3>
      <small v-if="overall">
        累计已消耗 <b>{{ overall.currentUsdTotal != null ? usd(overall.currentUsdTotal) : '未知' }}</b> · 已计价
        {{ overall.pricedAccounts }} 个<template v-if="overall.partialAccounts">（{{ overall.partialAccounts }} 个含未计价）</template>
      </small>
    </div>
    <p v-if="!hasData" class="cost-empty">等待后台采集 USD 计价数据。</p>
    <template v-else>
      <div class="cost-overall">
        <div>
          <span>周限预计满额总额</span>
          <strong>{{ overall?.projectedTotal[1] != null ? '≈ ' + usd(overall.projectedTotal[1]) : '待积累' }}</strong>
          <small>已覆盖 {{ overall?.coveredWeekAccounts ?? 0 }} / {{ overall?.eligibleAccounts ?? 0 }} 个有效订阅</small>
        </div>
        <div>
          <span>周限当前剩余</span>
          <strong>{{ overall?.remaining[1] != null ? '≈ ' + usd(overall.remaining[1]) : '待积累' }}</strong>
          <small>剔除降智后 {{ overall?.adjusted[1] != null ? '≈ ' + usd(overall.adjusted[1]) : '未知' }}</small>
        </div>
        <div>
          <span>5h 预计满额总额</span>
          <strong>{{ overall?.projectedTotal[0] != null ? '≈ ' + usd(overall.projectedTotal[0]) : '待积累' }}</strong>
          <small>已覆盖 {{ overall?.coveredFiveAccounts ?? 0 }} / {{ overall?.eligibleAccounts ?? 0 }} 个有效订阅</small>
        </div>
        <div>
          <span>5h 当前剩余</span>
          <strong>{{ overall?.remaining[0] != null ? '≈ ' + usd(overall.remaining[0]) : '待积累' }}</strong>
          <small>剔除降智后 {{ overall?.adjusted[0] != null ? '≈ ' + usd(overall.adjusted[0]) : '未知' }}</small>
        </div>
      </div>
      <div class="cost-plans">
        <article v-for="p in plans" :key="p.plan" class="cost-plan">
          <div class="op-line">
            <b>{{ planLabel(p.plan) }}</b>
            <small>{{ p.eligibleAccounts }} 有效 / 共 {{ p.totalAccounts }} 个 · {{ p.windowKinds.map(costWindowLabel).join(' / ') || '无窗口' }}</small>
          </div>
          <div class="cost-metric">
            <span>单个满额周限基准<em v-if="p.unitWeekSource">{{ p.unitWeekSource === 'exhausted' ? '实测' : '推算' }}</em></span>
            <strong>{{ p.unitWeekUsd != null ? usd(p.unitWeekUsd) : '待积累' }}</strong>
          </div>
          <div class="cost-lines">
            <p>
              <span>实测满额周限（{{ p.exhausted.sampleCount }} 期）</span>
              <b>{{ p.exhausted.median != null ? usd(p.exhausted.median) : '暂无' }}<small v-if="p.exhausted.mean != null"> · 均值 {{ usd(p.exhausted.mean) }}</small></b>
            </p>
            <p v-if="p.exhausted.min != null && p.exhausted.max != null" class="cost-range">
              实测区间 {{ usd(p.exhausted.min) }} – {{ usd(p.exhausted.max) }}
            </p>
            <p>
              <span>周期实时推算（{{ p.estimated.sampleCount }} 个）</span>
              <b>{{ p.estimated.median != null ? usd(p.estimated.median) : '暂无' }}<small v-if="p.estimated.weightedMean != null"> · 加权 {{ usd(p.estimated.weightedMean) }}</small></b>
            </p>
            <p v-if="p.estimated.p25 != null && p.estimated.p75 != null" class="cost-range">
              P25–P75 区间 {{ usd(p.estimated.p25) }} – {{ usd(p.estimated.p75) }}
            </p>
            <p>
              <span>5h 满额经验估值（{{ p.unitFiveSamples }} 个）</span>
              <b>{{ p.unitFiveUsd != null ? '≈ ' + usd(p.unitFiveUsd) : '待积累' }}</b>
            </p>
            <p>
              <span>套餐预计周限总额</span>
              <b>{{ p.projectedWeekTotalUsd != null ? '≈ ' + usd(p.projectedWeekTotalUsd) : '待积累' }}</b>
            </p>
            <p>
              <span>当前窗口已消耗</span>
              <b>{{ p.currentUsdTotal != null ? usd(p.currentUsdTotal) : '未知' }}<small>（{{ p.pricedAccounts }}/{{ p.totalAccounts }} 已计价）</small></b>
            </p>
          </div>
          <small v-if="excludedSummary(p)" class="cost-excluded">未纳入推算：{{ excludedSummary(p) }}</small>
        </article>
      </div>
      <small class="cost-note">
        数值为 CPR 按 Token 与内置 API 价格折算的等价美元，并非 OpenAI 官方美元余额。周限基准优先取满额耗尽（100%）实测中位数；5h 满额按本号 5h Token × 本周 $/Token ÷ 5h 已用比例的中位数经验估算。部分未计价或周限不足 10% 的账号不进入均值分母。
      </small>
    </template>
  </section>
</template>
<style scoped>
.cost-strip {
  justify-content: space-between;
  gap: 10px;
}
.cost-strip-main {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  text-align: left;
  flex-wrap: wrap;
}
.cost-strip-more {
  display: inline-flex;
  align-items: center;
  white-space: nowrap;
}
.cost-card h3 {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}
.cost-empty {
  margin: 10px 0 0;
  opacity: 0.72;
}
.cost-overall {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 12px;
  margin: 14px 0;
}
.cost-overall > div {
  background: color-mix(in srgb, currentColor 4%, transparent);
  border-radius: 12px;
  padding: 12px 14px;
  display: flex;
  flex-direction: column;
  gap: 4px;
}
.cost-overall span {
  font-size: 12.5px;
  opacity: 0.78;
}
.cost-overall strong {
  font-size: 20px;
  color: var(--z-color-green-on-container, #15803d);
}
.cost-plans {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(280px, 1fr));
  gap: 12px;
  margin-bottom: 10px;
}
.cost-plan {
  border: 1px solid var(--line, rgba(128, 128, 128, 0.2));
  border-radius: 12px;
  padding: 14px;
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.cost-metric {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 8px;
}
.cost-metric span {
  font-size: 13px;
  display: inline-flex;
  align-items: center;
  gap: 6px;
}
.cost-metric em {
  font-style: normal;
  font-size: 11px;
  padding: 1px 6px;
  border-radius: 999px;
  background: color-mix(in srgb, currentColor 10%, transparent);
}
.cost-metric strong {
  font-size: 22px;
}
.cost-lines {
  display: flex;
  flex-direction: column;
  gap: 5px;
  border-top: 1px solid var(--line, rgba(128, 128, 128, 0.2));
  padding-top: 8px;
}
.cost-lines p {
  margin: 0;
  display: flex;
  justify-content: space-between;
  gap: 8px;
  font-size: 13px;
  flex-wrap: wrap;
}
.cost-lines p > span {
  opacity: 0.78;
}
.cost-range {
  font-size: 12px;
  opacity: 0.68;
  justify-content: flex-end !important;
}
.cost-excluded,
.cost-note {
  white-space: normal;
  overflow-wrap: anywhere;
  opacity: 0.72;
  line-height: 1.45;
}
@media (max-width: 990px) {
  .cost-overall {
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 8px;
  }
  .cost-overall strong {
    font-size: 17px;
  }
  .cost-plans {
    grid-template-columns: 1fr;
  }
}
</style>
