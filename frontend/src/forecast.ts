import { clock, num, type Point } from './ops'
export const names = ['5h', '周限']
export function relative(at: number, start: number) {
  const minutes = Math.round((at - start) / 60000)
  return minutes
    ? '+' + (minutes >= 60 ? Math.floor(minutes / 60) + 'h' : '') + (minutes % 60 ? (minutes % 60) + 'm' : '')
    : '当前'
}
export function moment(at: number, start: number) {
  return (clock(at).slice(0, 5) === clock(start).slice(0, 5) ? '今天 ' : '明天 ') + clock(at).slice(-5)
}
export function delta(n: number) {
  return (n > 0.005 ? '+' : '') + num(Math.abs(n) < 0.005 ? 0 : n)
}
export function describe(points: Point[], threshold?: number | null) {
  if (!points.length) return null
  const start = points[0].at
  const minima = names.map((name, k) => {
    const i = points.reduce((best, p, index) => (p.balance[k] < points[best].balance[k] ? index : best), 0)
    const { balance, at } = points[i]
    return { name, k, i, at, value: balance[k], change: balance[k] - points[0].balance[k] }
  })
  const bottleneck = minima[0].value < minima[1].value ? 0 : 1
  const low = minima[bottleneck]
  const gaps = points.map((p, i) =>
    names.map((_, k) => {
      const value = i ? (p.unmet?.[k] ?? 0) - (points[i - 1].unmet?.[k] ?? 0) : 0
      return value > 1e-7 ? value : 0
    }),
  )
  const spans: { from: number; to: number }[] = []
  gaps.forEach((g, i) => {
    if (!g.some(Boolean)) return
    const previous = spans.at(-1)
    if (previous?.to === i - 1) previous.to = i
    else spans.push({ from: i - 1, to: i })
  })
  const totals = names.map((_, k) => gaps.reduce((s, g) => s + g[k], 0))
  const first = spans[0]
  const tight = threshold != null && low.value < threshold
  const state = first ? 'gap' : tight ? 'tight' : threshold == null ? 'unknown' : 'good'
  const duration = gaps.filter((g) => g.some(Boolean)).length * 15
  const period = first ? moment(points[first.from].at, start) + ' 至 ' + moment(points[first.to].at, start) : ''
  const conclusion = first
    ? '首段缺口预计出现在' +
      period +
      '，涉及' +
      names.filter((_, k) => gaps.slice(first.from + 1, first.to + 1).some((g) => g[k] > 0)).join(' 和 ') +
      '。'
    : tight
      ? low.name + '预计在' + moment(low.at, start) + ' 降至 ' + num(low.value) + ' 个，低于预警线。'
      : state === 'unknown'
        ? '当前快照没有预警阈值，等待下一次采样。'
        : '未来 24 小时两项余额均不低于预警线。' +
          low.name +
          '余量较少，' +
          moment(low.at, start) +
          ' 最低为 ' +
          num(low.value) +
          ' 个。'
  return { start, minima, bottleneck, gaps, spans, totals, state, duration, conclusion } as const
}

// 分段单调三次插值。拐点切线为零，避免平滑曲线越过真实最低余额。
export function smooth(p: [number, number][]) {
  if (!p.length) return ''
  const slope = p.slice(1).map(([x, y], i) => (y - p[i][1]) / (x - p[i][0] || 1))
  const tangent = p.map((_, i) => {
    if (!i) return slope[0]
    if (i === p.length - 1) return slope[i - 1]
    const a = slope[i - 1],
      b = slope[i]
    return a * b <= 0 ? 0 : (2 * a * b) / (a + b)
  })
  let path = 'M' + p[0].join(' ')
  for (let i = 1; i < p.length; i++) {
    const [x, y] = p[i - 1],
      [end, value] = p[i]
    const step = (end - x) / 3
    path +=
      'C' + [x + step, y + tangent[i - 1] * step, end - step, value - tangent[i] * step, end, value].join(' ')
  }
  return path
}
