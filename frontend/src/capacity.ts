import { request } from './api/request'
import { array, boolean, nonNegativeInteger, nullable, number, record, string } from './api/validation'

function percent(value: unknown, label: string) {
  const n = number(value, label)
  if (n < 0 || n > 100) throw new Error('额度百分比无效')
  return n
}

const reasons = new Map([
  ['disabled', '已停用'], ['authorization', '授权失效'], ['error', '账号异常或状态未知'],
  ['unsupported', '非 OpenAI OAuth 账号'], ['plan', '无订阅或套餐未识别'],
])

function parseRow(value: unknown) {
  const row = record(value, '额度记录')
  const id = string(row.id, '账号标识')
  if (row.excluded !== undefined) {
    const reason = reasons.get(string(row.excluded, '排除原因'))
    if (!reason) throw new Error('未知排除原因')
    return { id, reason, five: null, week: null }
  }
  return {
    id, reason: null,
    five: nullable(row.five, percent, '5 小时剩余'),
    week: nullable(row.week, percent, '周限剩余'),
  }
}

export async function readCapacity(stopped = () => false) {
  const ids = new Set<string>()
  const details: { id: string; reason: string }[] = []
  const result = { eligible: 0, excluded: 0, details, five: { sum: 0, known: 0 }, week: { sum: 0, known: 0 } }
  let total: number | undefined
  for (let page = 1; page <= 10000 && !stopped(); page++) {
    const data = record(await request('GET', 'api/capacity', undefined, 'page=' + page), '剩余额度')
    const count = nonNegativeInteger(data.total, '账号总数')
    if (total !== undefined && count !== total) throw new Error('账号数量变化，请刷新')
    total = count
    for (const row of array(data.rows, parseRow, '额度列表')) {
      if (!row.id || ids.has(row.id)) throw new Error('额度分页异常，请刷新')
      ids.add(row.id)
      if (row.reason) {
        result.excluded++
        details.push({ id: row.id, reason: row.reason })
        continue
      }
      result.eligible++
      if (row.five === null || row.week === null) {
        const label = row.week !== null ? '5 小时' : row.five !== null ? '周限' : '两个窗口'
        details.push({ id: row.id, reason: label + '缺少有效快照' })
      }
      for (const key of ['five', 'week'] as const) {
        const remaining = row[key]
        if (remaining === null) continue
        result[key].sum += remaining
        result[key].known++
      }
    }
    if (!boolean(data.more, '分页状态')) {
      return result
    }
  }
  throw new Error('额度统计未完成')
}
