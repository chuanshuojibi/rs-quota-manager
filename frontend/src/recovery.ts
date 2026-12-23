import type { AccountOps } from './ops'

export const DAY = 86400000
export const beijingDay = (ms: number) => Math.floor((ms + 8 * 3600000) / DAY)
export function recoveries(rows: AccountOps[], now: number) {
  return rows
    .filter((r) => !r.reason)
    .flatMap((r) =>
      r.reset.flatMap((at, k) => {
        if (at == null || at <= now || at > now + 7 * DAY) return []
        const raw = r.raw[k]
        const blocked = k === 0 && r.raw[1] === 0 && !(r.reset[1] && r.reset[1] > now && r.reset[1] <= at)
        return [{ at, k, id: r.id, gain: raw == null ? null : 1 - raw, blocked }]
      }),
    )
    .sort((a, b) => a.at - b.at)
}
export type Recovery = ReturnType<typeof recoveries>[number]
export function calendarDays(events: Recovery[], now: number) {
  const today = beijingDay(now)
  const monday = today - ((new Date(today * DAY).getUTCDay() + 6) % 7)
  const buckets = new Map<number, Recovery[]>()
  for (const event of events) {
    const key = beijingDay(event.at)
    const items = buckets.get(key) ?? []
    items.push(event)
    buckets.set(key, items)
  }
  return Array.from({ length: 14 }, (_, i) => {
    const key = monday + i
    const date = new Date(key * DAY)
    const items = buckets.get(key) ?? []
    const windows = [0, 1].map((k) => items.filter((e) => e.k === k))
    const gains = windows.map((group) => {
      const known = group.filter((e) => !e.blocked && e.gain != null)
      const missing = group.filter((e) => !e.blocked && e.gain == null).length
      return { value: missing && !known.length ? null : known.reduce((s, e) => s + e.gain!, 0), missing }
    })
    return {
      key,
      month: date.getUTCMonth() + 1,
      year: date.getUTCFullYear(),
      day: date.getUTCDate(),
      weekday: i % 7,
      today: key === today,
      enabled: key >= today && key <= today + 7,
      items,
      counts: windows.map((w) => w.length),
      gains,
    }
  })
}
export function heatLevel(value: number | null, peak: number) {
  return !value || peak <= 0 ? 0 : Math.min(1, value / peak)
}
