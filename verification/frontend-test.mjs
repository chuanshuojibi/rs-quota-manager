import assert from 'node:assert/strict'
import { fileURLToPath } from 'node:url'
import { createServer } from '../frontend/node_modules/vite/dist/node/index.js'

const server = await createServer({ root: fileURLToPath(new URL('../frontend', import.meta.url)), server: { middlewareMode: true }, appType: 'custom', logLevel: 'error' })
const passed = []
const check = name => passed.push(name)
try {
  const { request } = await server.ssrLoadModule('/src/api/request.ts')
  const { api } = await server.ssrLoadModule('/src/api/index.ts')
  const { parsePage, parseSettings, parseUpdate } = await server.ssrLoadModule('/src/api/schemas/quota.ts')
  const { csv, isFree, firstExpiry } = await server.ssrLoadModule('/src/format.ts')
  const now = Date.parse('2026-01-01T00:00:00Z')
  const { recoveries, calendarDays, heatLevel, DAY } = await server.ssrLoadModule('/src/recovery.ts')
  const start = Date.parse('2026-12-31T15:59:00Z')
  const rows = [
    {id:'a',raw:[0.5,0],reset:[start+1000,start+7*DAY]},
    {id:'b',raw:[0,0],reset:[start+60000,start+60000]},
    {id:'c',raw:[0,1],reset:[start,start+7*DAY+1]},
    {id:'d',reason:'disabled',raw:[0,0],reset:[start+1,start+2]},
  ]
  const ev = recoveries(rows,start)
  assert.equal(ev.length,4)
  const days = calendarDays(ev,start).filter(d=>d.enabled)
  assert.equal(days.length,8)
  assert.equal(days[0].weekday,3)
  assert.equal(days[0].gains[0].value,0)
  assert.deepEqual([days[1].year,days[1].month,days[1].day],[2027,1,1])
  assert.equal(days[1].gains[0].value,1)
  assert.equal(days[7].gains[1].value,1)
  assert.equal(calendarDays([],start+60000).find(d=>d.today).day,1)
  check('Beijing calendar crosses midnight and year, respects 168h and weekly gating')
  assert.equal(heatLevel(null,0),0)
  assert.equal(heatLevel(0,1),0)
  assert.equal(heatLevel(6.55,6.55),1)
  assert.ok(heatLevel(5.48,6.55)<heatLevel(5.95,6.55))
  check('Heat intensity distinguishes close amounts and handles missing data')
  const { describe, smooth } = await server.ssrLoadModule('/src/forecast.ts')
  const samples = [4, 0, 0, 3, 0].map((v, i) => ({
    at: now + i * 900000, balance: [v, 3], unmet: [[0, 1, 2, 2, 2.5][i], 0],
  }))
  const forecast = describe(samples, 2)
  assert.equal(forecast.minima[0].i, 1)
  assert.deepEqual(forecast.spans, [{from: 0, to: 2}, {from: 3, to: 4}])
  assert.deepEqual(forecast.totals, [2.5, 0])
  assert.equal(forecast.duration, 45)
  check('Separate shortfalls exclude the recovery interval and retain the earliest minimum')
  const segments = smooth(samples.map((p, i) => [i, p.balance[0]])).split('C').slice(1)
  assert.equal(segments.length, 4)
  segments.forEach((s, i) => {
    const [, a, , b, x, y] = s.split(' ').map(Number)
    const start = samples[i].balance[0]
    assert.deepEqual([x, y], [i + 1, samples[i + 1].balance[0]])
    assert.ok([a, b].every(v => v >= Math.min(start, y) && v <= Math.max(start, y)))
  })
  check('Smoothed curves pass through every sample without overshooting a trough or recovery')
  const expiry = credits => firstExpiry({ state: { cards: { credits } } }, now)
  const card = (day, status = 'available') => ({ status, expiresAt: day && new Date(now + day * 86400000).toISOString() })
  assert.equal(expiry([card(-1), card(null), card(5), card(1, 'used'), card(2)]), now + 172800000)
  assert.equal(expiry([card(null), card(-1), { status: 'available', expiresAt: 'invalid' }]), Infinity)
  check('Expiry order ignores used, expired and undated credits')
  globalThis.window = {}
  await assert.rejects(api.settings(), /宿主桥不可用/)
  check('Missing host bridge fails without network fallback')
  const calls = []
  const reply = (data, status = 200, contentType = 'application/json') => ({ status, contentType, body: new TextEncoder().encode(JSON.stringify(data)).buffer })
  const { readCapacity } = await server.ssrLoadModule('/src/capacity.ts')
  const first = { id: 'a', five: 75, week: 40 }
  const second = { id: 'b', five: 50, week: 85 }
  const pages = [[first], [second, { id: 'c', five: null, week: 25 }]]
  window.codexProxyPlugin = { version: 2, request: async input => {
    assert.equal(input.path, 'api/capacity')
    const page = Number(new URLSearchParams(input.query).get('page'))
    return reply({ rows: pages[page - 1], total: pages.flat().length, more: page < pages.length })
  } }
  assert.deepEqual(await readCapacity(), { eligible: 3, excluded: 0, details: [{ id: 'c', reason: '5 小时缺少有效快照' }], five: { sum: 125, known: 2 }, week: { sum: 150, known: 3 } })
  pages[1] = [{ id: 'b', five: 0, week: 80 }, { id: 'c', five: 90, week: 0 }, { id: 'd', excluded: 'disabled' }]
  assert.deepEqual(await readCapacity(), { eligible: 3, excluded: 1, details: [{ id: 'd', reason: '已停用' }],
    five: { sum: 75, known: 3 }, week: { sum: 120, known: 3 } })
  check('Weekly exhaustion zeroes both windows while five-hour exhaustion preserves weekly capacity')
  pages[1] = [{ id: 'b', five: 100, week: null }, { id: 'c', five: null, week: 0 }, { id: 'd', five: 100, week: 1 }]
  assert.deepEqual(await readCapacity(), { eligible: 4, excluded: 0,
    details: [{ id: 'b', reason: '周限缺少有效快照，两个窗口均未计入' }],
    five: { sum: 175, known: 3 }, week: { sum: 41, known: 3 } })
  check('Unknown weekly quota suppresses both balances and positive weekly quota preserves five-hour percentage')
  pages[1] = [first]
  await assert.rejects(readCapacity(), /分页异常/)
  pages[1] = [{ ...second, week: 105 }]
  await assert.rejects(readCapacity(), /百分比无效/)
  pages.splice(0, 2, [])
  assert.equal((await readCapacity()).eligible, 0)
  check('Window totals, missing values, empty list, duplicate pages and invalid percentages')
  let response = reply({ value: { automatic: false, checkIntervalSeconds: 30, cardsRefreshSeconds: 3600, batchSize: 20 }, version: null })
  window.codexProxyPlugin = { version: 2, theme: 'light', request: async input => { calls.push(input); return response } }
  assert.equal((await api.settings()).value.automatic, false)
  assert.deepEqual(calls.at(-1), { method: 'GET', path: 'api/settings' })
  check('GET uses only public bridge and sends no synthetic content type')
  response.contentType = 'Application/JSON; charset=utf-8'
  await api.settings()
  check('JSON media type normalization matches official example')
  const settings = { automatic: false, checkIntervalSeconds: 60, cardsRefreshSeconds: 3600, batchSize: 10 }
  await api.saveSettings(settings, 2)
  assert.deepEqual(JSON.parse(calls.at(-1).body), { value: settings, expectedVersion: 2 })
  assert.equal(calls.at(-1).contentType, 'application/json')
  check('POST preserves JSON data and optimistic concurrency version')
  for (const path of ['', '/api/settings', 'https://example.com', '../api/settings', 'api/settings?x=1', 'api/../settings']) await assert.rejects(request('GET', path), /相对路径/)
  check('Absolute paths, traversal and unregistered route syntax are rejected locally')
  response = { status: 200, contentType: 'application/json', body: new TextEncoder().encode('{').buffer }
  await assert.rejects(api.settings(), /无效 JSON/)
  response = reply({}, 200, 'text/html')
  await assert.rejects(api.settings(), /内容类型/)
  check('Invalid JSON and unexpected response types fail explicitly')
  response = reply({ error: { message: '设置冲突' } }, 409)
  await assert.rejects(api.settings(), /设置冲突/)
  response = reply(['untrusted'], 502)
  await assert.rejects(api.settings(), /HTTP 502/)
  check('Structured errors and malformed error payloads are handled safely')
  const stamp = Date.now()
  const state = { automatic: false, cards: { availableCount: 1, credits: [{ id: 'card-1', status: 'available', title: 'Weekly', expiresAt: new Date(stamp + 86400000).toISOString(), expiresAtDisplay: null, resetType: 'full' }] }, cardsObservedAtMs: stamp, cardsCheckedAtMs: stamp, error: null, pending: null, awaitingRecovery: false, lastAttemptAtMs: null, history: [] }
  const row = { account: { account_id: 'acct-1', provider_id: 'openai', name: '=sample full name', email: 'sample@example.com', enabled: false, authentication_kind: 'oauth', plan_type: 'team' }, state, quota: { account_id: 'acct-1', observed_at_ms: stamp, windows: [{ key: 'codex:604800s', window_seconds: 604800, used_percent: 100, reset_at_ms: stamp + 86400000 }] } }
  const page = { accounts: [row], excludedPending: [], nextCursor: 'cursor &/next', generatedAtMs: stamp }
  assert.deepEqual(parsePage(page), page)
  response = reply(page)
  await api.accounts('cursor &/next')
  assert.equal(new URLSearchParams(calls.at(-1).query).get('cursor'), 'cursor &/next')
  check('Account page decoder preserves email, pause state, membership and cursor encoding')
  assert.throws(() => parsePage({ ...page, accounts: [{ ...row, state: { ...state, automatic: 'false' } }] }), /自动使用/)
  assert.throws(() => parsePage({ ...page, accounts: [{ ...row, state: { ...state, cards: { availableCount: -1, credits: [] } } }] }), /卡片数量/)
  assert.throws(() => parseUpdate({ state, quota: {} }), /额度账号/)
  assert.throws(() => parseSettings({ value: { ...settings, automatic: 'false' }, version: 1 }), /自动使用/)
  check('Malformed successful responses cannot silently become business state')
  const uncertain = { ...state, pending: { requestId: 'original-request', creditId: 'card-1', startedAtMs: stamp, automatic: false }, history: [{ atMs: stamp, requestId: 'previous', creditId: null, automatic: false, code: 'reset' }] }
  assert.deepEqual(parseUpdate({ state: uncertain, quota: null }), { state: uncertain, quota: null })
  response = reply({ state: uncertain, quota: null })
  await api.retry('acct-1', 'original-request')
  assert.equal(JSON.parse(calls.at(-1).body).requestId, 'original-request')
  check('Unknown result and retry retain original durable request ID')
  const exported = csv([row])
  assert.ok(exported.startsWith('\uFEFF'))
  assert.ok(exported.includes('"acct-1"') && exported.includes('"\'=sample full name"') && exported.includes('"sample@example.com"'))
  assert.ok(isFree({ ...row, account: { ...row.account, plan_type: ' Free ' } }))
  check('CSV retains full identity and formula escaping; Free scope remains normalized')
  const { overlay, health, pendingFive, matchesOps, five } = await server.ssrLoadModule('/src/ops.ts')
  const opBase = { id: 'acct-1', reason: null, status: 'normal', groups: [], observed: stamp - 300000, auth: null, quality: null, raw: [null, 0.51], reset: [null, stamp + 86400000], cards: 0 }
  const freshRow = { ...row, quota: { account_id: 'acct-1', observed_at_ms: stamp, windows: [
    { key: 'codex:18000s', window_seconds: 18000, used_percent: 0, reset_at_ms: stamp + 18000000 },
    { key: 'codex:604800s', window_seconds: 604800, used_percent: 49, reset_at_ms: stamp + 86400000 },
  ] } }
  const refreshedOp = overlay(freshRow, opBase, stamp)
  assert.equal(five(refreshedOp), 1)
  assert.equal(refreshedOp.reset[0], stamp + 18000000)
  assert.equal(health(refreshedOp), '正常')
  assert.equal(pendingFive(refreshedOp), false)
  assert.equal(matchesOps('issues', refreshedOp, stamp), false)
  const expiredRow = { ...row, quota: { account_id: 'acct-1', observed_at_ms: stamp - 400000, windows: [
    { key: 'codex:18000s', window_seconds: 18000, used_percent: 15, reset_at_ms: stamp - 1000 },
    { key: 'codex:604800s', window_seconds: 604800, used_percent: 25, reset_at_ms: stamp + 86400000 },
  ] } }
  const expiredOp = overlay(expiredRow, opBase, stamp)
  assert.equal(pendingFive(expiredOp), true)
  assert.equal(health(expiredOp), '待刷新')
  assert.equal(matchesOps('issues', expiredOp, stamp), true)
  assert.equal(matchesOps('coverage', expiredOp, stamp), true)
  const missingRow = { ...row, quota: { account_id: 'acct-1', observed_at_ms: stamp - 400000, windows: [
    { key: 'codex:604800s', window_seconds: 604800, used_percent: 25, reset_at_ms: stamp + 86400000 },
  ] } }
  const missingOp = overlay(missingRow, opBase, stamp)
  assert.equal(pendingFive(missingOp), false)
  assert.equal(health(missingOp), '缺少数据')
  assert.equal(matchesOps('issues', missingOp, stamp), true)
  const duplicateRow = { ...row, quota: { account_id: 'acct-1', observed_at_ms: stamp, windows: [
    { key: 'codex:18000s', window_seconds: 18000, used_percent: 0, reset_at_ms: stamp + 18000000 },
    { key: 'codex:18000s', window_seconds: 18000, used_percent: 5, reset_at_ms: stamp + 18000000 },
    { key: 'codex:604800s', window_seconds: 604800, used_percent: 25, reset_at_ms: stamp + 86400000 },
  ] } }
  assert.equal(five(overlay(duplicateRow, opBase, stamp)), null)
  const disabledOp = { ...opBase, reason: 'disabled' }
  assert.equal(overlay(freshRow, disabledOp, stamp), disabledOp)
  assert.equal(matchesOps('ready', opBase, stamp), false)
  assert.equal(matchesOps('ready', refreshedOp, stamp), true)
  const exhaustedRow = { ...row, quota: { account_id: 'acct-1', observed_at_ms: stamp, windows: [
    { key: 'codex:18000s', window_seconds: 18000, used_percent: 10, reset_at_ms: stamp + 18000000 },
    { key: 'codex:604800s', window_seconds: 604800, used_percent: 100, reset_at_ms: stamp + 86400000 },
  ] } }
  assert.equal(matchesOps('week', overlay(exhaustedRow, opBase, stamp), stamp), true)
  check('Fresh quota overlay updates 5h/ready/week immediately and expired idle windows separate 待刷新 from 缺少数据')
  const { usd, costLabel, costWindowLabel } = await server.ssrLoadModule('/src/ops.ts')
  assert.equal(usd(null), '未知')
  assert.equal(usd(NaN), '未知')
  assert.equal(usd(1234.5), '$1,234.50')
  assert.equal(costLabel({ window: 'weekly', status: 'partial', usd: 18.4 }), '$18.40*')
  assert.equal(costLabel({ window: 'weekly', status: 'unknown', usd: null }), '未知')
  assert.equal(costWindowLabel('weekly'), '周限周期')
  check('USD formatting distinguishes partial, unknown and window labels')
  console.log(JSON.stringify({ passed: passed.length, tests: passed, productionRequests: 0 }, null, 2))
} finally { delete globalThis.window; await server.close() }
