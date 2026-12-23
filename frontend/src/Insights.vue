<script setup lang="ts">
import type { Report } from './ops'
import { num } from './ops'
defineProps<{ report: Report; resources?: boolean }>()
const unit = (n?: number | null) => (n == null ? '—' : n.toFixed(2))
</script>
<template>
  <section v-if="resources" class="op-panel perf">
    <div class="op-line">
      <h3>插件资源</h3>
      <small>采样耗时 {{ report.insights?.ms ?? '—' }} ms</small>
    </div>
    <div class="resource-grid">
      <div v-for="(r, i) in report.insights?.resources" :key="i">
        <div class="op-line">
          <b>{{ ['周限与重置卡', '账号重新授权', '账号降智检测'][i] }}</b
          ><small :class="{ 'op-risk': i && !report.summary.sources[i - 1] }">{{
            i && !report.summary.sources[i - 1] ? '来源离线' : '已连接'
          }}</small>
        </div>
        <p>
          CPU <strong>{{ r?.cpu == null ? '—' : unit(r.cpu) + '%' }}</strong
          >　内存 <strong>{{ r?.rss == null ? '—' : (r.rss / 1048576).toFixed(1) + ' MiB' }}</strong>
        </p>
      </div>
    </div>
    <small>CPU 为两次采样间的平均占用，单核为 100%。内存为 Linux 进程 RSS，不含子进程。首样本或未上报显示 —。</small>
  </section>
  <section v-else class="op-panel perf">
    <h3>消耗趋势与预测偏差</h3>
    <div class="analysis">
      <div v-for="w in report.insights?.windows" :key="w.hours">
        <b>近 {{ w.hours === 168 ? '7 天' : w.hours + ' 小时' }}</b>
        <p>
          5h 消耗 <strong>{{ num(w.used?.[0]) }}</strong>
        </p>
        <p>
          周限消耗 <strong>{{ num(w.used?.[1]) }}</strong>
        </p>
        <small>已观测 {{ (w.duration / 3600000).toFixed(1) }} h</small>
        <div class="deviation">
          {{ w.samples ? '偏差 ' + unit(w.mae?.[0]) + ' / ' + unit(w.mae?.[1]) : '等待预测样本' }}<br /><small
            >{{ w.samples }} 组对照</small
          >
        </div>
      </div>
    </div>
    <small
      >单位为满额账号等值。按采样结束时间汇总，缺失时段不补算。偏差为提前 1 小时预测与实测的平均绝对差（5h /
      周限），越小越好。仅比较双窗口完整且检测来源可用的样本。</small
    >
  </section>
</template>
<style scoped>
.perf small {
  white-space: normal;
  overflow-wrap: anywhere;
}
.resource-grid,
.analysis {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 12px;
  margin: 14px 0;
}
.analysis {
  grid-template-columns: repeat(4, minmax(0, 1fr));
}
.resource-grid > div,
.analysis > div {
  background: color-mix(in srgb, currentColor 4%, transparent);
  border-radius: 12px;
  padding: 14px;
}
.perf strong {
  font-size: 17px;
  color: var(--z-color-blue-on-container);
}
.perf p {
  margin: 8px 0 0;
}
.deviation {
  border-top: 1px solid var(--line);
  margin-top: 10px;
  padding-top: 10px;
}
@media (max-width: 990px) {
  .resource-grid {
    grid-template-columns: 1fr;
  }
  .analysis {
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 6px;
  }
  .analysis > div {
    padding: 10px;
  }
  .perf strong {
    font-size: 14px;
  }
}
</style>
