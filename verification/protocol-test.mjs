import assert from 'node:assert/strict'
import { spawn, execFileSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'

const binary = process.argv[2] || fileURLToPath(new URL(`../backend/target/debug/quota-manager${process.platform === 'win32' ? '.exe' : ''}`, import.meta.url))
const peer=process.env.OPS_PEER
const pluginId='personal.'+(peer||'quota-manager')
const linked=new Map()
let rowPartReads=0
let unavailable=false,duplicatePage=false, opsActions=0,large=0, sendCount=0, monitorPayload
const stamp = Date.now()
const account = (id, enabled = true, plan = 'team') => ({ account_id: id, provider_id: 'openai', name: `team+${id}+2026/10/28+workspace3`, email: `${id}@example.com`, group_ids: [], enabled, updated_at_ms: stamp, plan })
const accounts = [account('acct_001'), account('acct_002', false), account('acct_003'), account('acct_004'), account('acct_005'), account('acct_006', true, 'free'), account('acct_007', true, ' Free '), account('acct_008', true, 'plus')]
accounts[7].name = 'free-prefix-but-paid-plus@example.com'
const quota = (id, used = 25, key = 'codex:604800s', seconds = 604800) => ({ schema_version: 1, account_id: id, observed_at_ms: Date.now(), windows: [{ key, window_seconds: seconds, used_percent: used, reset_at_ms: stamp + 86400000 }] })
const quotas = new Map(accounts.map(a => [a.account_id, quota(a.account_id)]))
const cards = new Map(accounts.map(a => [a.account_id, { availableCount: 2, credits: [
  { id: `${a.account_id}_late`, status: 'available', title: 'Full reset (Weekly + 5 hr)', resetType: 'full', expiresAt: new Date(stamp + 86400000 * 7).toISOString(), expiresAtDisplay: null },
  { id: `${a.account_id}_early`, status: 'available', title: 'Full reset (Weekly + 5 hr)', resetType: 'full', expiresAt: new Date(stamp + 86400000 * 2).toISOString(), expiresAtDisplay: null },
] }]))
const records = new Map(), posts = [], refreshCalls = [], reads = [], handles = new Map()
const runtimeAccount = a => ({ account_id: a.account_id, provider_id: a.provider_id, name: a.name, email: a.email, enabled: a.enabled,
  credential_revision: 1, upstream_user_id: null, upstream_account_id: null, plan_type: a.plan, authentication_kind: 'oauth', credential_state: 'ready', has_refresh_token: true, access_token_expires_at_ms: null, next_refresh_at_ms: null })
let consumeMode = 'reset', child, buffered, pending, ready, sequence = 99, errors = '', activeMode = 'normal', incarnation, handleSequence = 0, runtimeReads = 0, cardQueries = 0, failSelectionWrite = false

function encodeFrame({ context, handshake, params, result, error, ...header }, payload = Buffer.alloc(0)) {
  const encode = value => value === undefined ? Buffer.alloc(0) : Buffer.from(JSON.stringify(value))
  const contextBytes = encode(context)
  const data = encode({ hello: handshake, call: params, result, error }[header.type])
  if (contextBytes.length) header.context_bytes = contextBytes.length
  if (data.length) header.data_bytes = data.length
  const control = encode(header), prefix = Buffer.alloc(12)
  prefix.writeUInt32BE(control.length)
  prefix.writeBigUInt64BE(BigInt(contextBytes.length + data.length + payload.length), 4)
  return Buffer.concat([prefix, control, contextBytes, data, payload])
}

function send(meta, payload = Buffer.alloc(0)) {
  if (!(payload instanceof Buffer)) payload = Buffer.from(JSON.stringify(payload))
  child.stdin.write(encodeFrame(meta, payload))
}
function result(id, value = {}, payload = Buffer.alloc(0)) { send({ type: 'result', id, result: value }, payload) }
function error(id, code = 'rejected') { send({ type: 'error', id, error: { code, message: 'mock rejection', send_state: 'not_sent' } }) }
async function callback(meta, payload) {
  reads.push(meta.method)
  const data = payload.length ? JSON.parse(payload.toString()) : meta.params
  if (meta.method === 'host.data.accounts.list' || meta.method === 'host.auth.list') {
    const start = data.cursor ? accounts.findIndex(a => a.account_id === data.cursor) + 1 : 0
    const batch = accounts.slice(start, start + Math.min(data.limit, 2))
    return result(meta.id, {}, { ...(meta.method === 'host.data.accounts.list' ? {schema_version:1} : {}), accounts: meta.method === 'host.auth.list' ? batch.map(runtimeAccount) : batch, next_cursor: start + batch.length < accounts.length ? batch.at(-1).account_id : null })
  }
  if (meta.method === 'host.data.quota.get' || meta.method === 'host.quota_observations.refresh') {
    const q = structuredClone(quotas.get(data.account_id))
    if (meta.method.includes('refresh')) {
      refreshCalls.push(data.account_id)
      if (activeMode === 'refresh_error') return error(meta.id, 'upstream')
      q.observed_at_ms = Date.now()
      if (activeMode === 'recovered') q.windows[0].used_percent = 10
    }
    return result(meta.id, {}, q)
  }
  if (meta.method === 'host.auth.get_runtime') {
    runtimeReads++
    const a = accounts.find(a => a.account_id === data.account_id)
    return result(meta.id, {}, runtimeAccount(a))
  }
  if (meta.method === 'host.state.get' && data.key.startsWith('ops/ops/rows/')) rowPartReads++
  if (meta.method === 'host.state.get') return result(meta.id, { record: records.get(data.key) ?? null })
  if (meta.method === 'host.state.put') {
    if (data.key === 'automation' && failSelectionWrite) { failSelectionWrite = false; return error(meta.id) }
    const existing = records.get(data.key)
    if ((existing?.version ?? null) !== data.expected_version) return error(meta.id, 'conflict')
    const version = (existing?.version ?? 0) + 1
    records.set(data.key, { value: structuredClone(data.value), version, schema_version: 1 })
    return result(meta.id, { version })
  }
  if(meta.method==='host.http.do_stream'){
    assert.equal(meta.params.url,'https://monitor.invalid/api/v1/snapshots')
    assert.doesNotMatch(JSON.stringify(data),/acct_|email|example.com|password|private|monitorToken|accountId/)
    monitorPayload=data
    return result(meta.id,{status:++sendCount===1?503:204,http_version:'HTTP/1.1',headers:[],trailers:[],stream:'stub'})
  }
  if(meta.method==='host.http.stream_close')return result(meta.id,{})
  if (meta.method === 'host.services.call') {
    assert.equal(data.operation, 'accounts.subscription')
    assert.deepEqual(data.input, ['test', null])
    return result(meta.id, { Ok: {
      upstream: { id: 'sub_secret_should_not_leak', account_id: 'acct_secret_id' },
      starts_at: '2026-12-01T08:00:00+08:00',
      expires_at: '2027-01-01T08:00:00+08:00',
      plan_type: 'team',
      is_active: true,
      is_delinquent: true,
      delinquent_since: '2026-12-28T08:00:00+08:00',
      grace_ends_at: '2027-01-05T08:00:00+08:00',
      will_renew: false,
      billing_period: 'monthly',
      billing_currency: 'USD',
      observed_at: '2027-01-01T04:00:00Z',
    } })
  }
  if (meta.method === 'host.http.dispatch') {
    const url = new URL(meta.params.uri, 'http://mock.invalid'), id = url.searchParams.get('accountId') || data.accountId
    if (url.pathname.startsWith('/api/admin/plugins/extensions')) {
      const plugins=['reauth-manager','modeltrace-health']
      const handle='body_'+ ++handleSequence
      const listing=large&&linked.size?Array.from(linked.values(),x=>x.view):plugins.map(id=>({pages:[{id}],target:{instanceId:id,artifactSha256:'abcdef',revision:1},routes:[{method:'GET',path:'api/ops-summary'}]}))
      if (meta.params.method==='POST') {
        assert.ok(url.pathname.endsWith('/ops-focus')||url.pathname.endsWith('/submit'))
        assert.equal(data.accountIds?.length??1,1)
        opsActions++
      }
      const info=meta.params.method==='POST'?{ok:true,submitted:['mock']}:
        url.pathname.endsWith('extensions')?{code:200,data:unavailable?[]:listing}:large&&linked.size?linked.get(url.pathname.split('/')[5]).summary:{version:1,total:1,items:[{id:'test',verdict:url.pathname.includes('modeltrace')?'degraded':undefined}]}
      handles.set(handle, Buffer.from(JSON.stringify(info)))
      return result(meta.id,{status:200,version:'HTTP/1.1',headers:[],body:{kind:'handle',handle},response:null,session:false})
    }
    if (url.pathname === '/api/admin/queues') {
      assert.equal(meta.params.method, 'POST')
      assert.ok(Array.isArray(data.accountIds) && data.accountIds.length >= 1 && data.accountIds.length <= 200)
      const handle = 'queues_' + ++handleSequence
      const accountsRes = data.accountIds.map((aid, idx) => ({
        accountId: aid,
        ordinary: { waiting: idx === 0 ? 2 : 0, inFlight: idx === 0 ? 3 : 1 },
        reserved: { waiting: 0, inFlight: idx === 0 ? 1 : 0 },
      }))
      handles.set(handle, Buffer.from(JSON.stringify({ code: 200, data: { accounts: accountsRes, clientKeys: [] } })))
      return result(meta.id, { status: 200, version: 'HTTP/1.1', headers: [], body: { kind: 'handle', handle }, response: null, session: false })
    }
    if (url.pathname === '/api/admin/accounts/personal-info') {
      assert.equal(meta.params.method,'GET')
      assert.equal(url.searchParams.get('accountId'),'test')
      const handle='expiry_'+ ++handleSequence
      handles.set(handle,Buffer.from(JSON.stringify({code:200,data:{profile:{name:'private'},subscription:{expiresAt:'2027-01-01T08:00:00+08:00'}}})))
      return result(meta.id,{status:200,version:'HTTP/1.1',headers:[],body:{kind:'handle',handle},response:null,session:false})
    }
    if (url.pathname === '/api/admin/accounts') {
      assert.equal(meta.params.method, 'GET')
      assert.equal(url.searchParams.has('provider'), false)
      assert.equal(url.searchParams.has('status'), false)
      assert.equal(url.searchParams.get('pageSize'), '50')
      const futureReset = new Date(Date.now() + 3 * 86400000).toISOString()
      const window = (windowSeconds, usedPercent) => ({ key: 'codex:' + windowSeconds + 's', accountWide: true, windowSeconds, usedPercent, resetAt: futureReset, localUsage: windowSeconds === 18000 ? { totalTokens: 200 } : undefined })
      const base = { id: 'test', provider: 'openai', enabled: true, authenticationKind: 'oauth', status: 'normal', planType: 'Team',
        notes: 'private', quota: { windows: [window(18000, 25), window(604800, 60)] },
        usage: { windowKind: 'weekly', costEstimateStatus: 'known', costs: [{ currency: 'USD', estimatedAmount: '30.00' }], totalTokens: 1000, requestCount: 10 } }
      const pn=Number(url.searchParams.get('page'))
      const items = large?Array.from({length:Math.min(50,large-(pn-1)*50)},(_,i)=>({...base,id:duplicatePage?'repeat':'acct_'+String(i+(pn-1)*50).padStart(3,'0'),email:'private@example.com'})):[base, { ...base, id: 'missing', quota: { windows: [window(18000, 50)] } },
        { ...base, id: 'disabled', enabled: false }, { ...base, id: 'free', planType: 'Free' },
        { ...base, id: 'unknown', planType: null }, { ...base, id: 'error', status: 'error' },
        { ...base, id: 'external', provider: 'xai' }, { ...base, id: 'key', authenticationKind: 'api_key' },
        { ...base, id: 'expired', status: 'error', errorReason: 'credential_expired' },
        { ...base, id: 'limited', status: 'rate_limited', quota: { windows: [window(18000, 100), window(604800, 20)] } },
        { ...base, id: 'exhausted', status: 'quota_exhausted', quota: { windows: [window(18000, 10), window(604800, 100)] } },
        { ...base, id: 'paused', status: 'quota_paused' }]
      const handle = 'body_' + ++handleSequence
      handles.set(handle, Buffer.from(JSON.stringify({ code: 200, data: { items, page: { page: pn, total: large||items.length } } })))
      return result(meta.id, { status: 200, version: 'HTTP/1.1', headers: [], body: { kind: 'handle', handle }, response: null, session: false })
    }
    assert.equal(url.pathname, '/api/admin/accounts/reset-credits')
    let envelope
    if (meta.params.method === 'GET') { cardQueries++; envelope = { code: 200, message: 'ok', data: cards.get(id) }; if (activeMode === 'downgraded') accounts.find(a=>a.account_id===id).plan = 'free'; if (activeMode === 'automation_off') { records.get('settings').value.automatic = false; records.get('settings').version++ } }
    else {
      assert.equal(meta.params.method, 'POST')
      const state = records.get(`account/${id}`).value
      assert.equal(state.pending.requestId, data.redeemRequestId, 'Pending UUID must be durable before POST')
      assert.equal(state.pending.creditId, data.creditId)
      assert.match(data.redeemRequestId, /^[\da-f]{8}-[\da-f]{4}-4[\da-f]{3}-[89ab][\da-f]{3}-[\da-f]{12}$/)
      posts.push(structuredClone(data))
      if (consumeMode === 'uncertain') return error(meta.id, 'uncertain')
      if (consumeMode === 'invalid') envelope = { code: 200, message: 'ok', data: {} }
      else {
        const c = cards.get(id)
        c.availableCount = Math.max(0, c.availableCount - 1); c.credits = c.credits.filter(c => c.id !== data.creditId)
        quotas.set(id, quota(id, 0))
        envelope = { code: 200, message: 'ok', data: { code: consumeMode, credit: null } }
      }
    }
    const handle = `body_${++handleSequence}`; handles.set(handle, Buffer.from(JSON.stringify(envelope)))
    return result(meta.id, { status: 200, version: 'HTTP/1.1', headers: [], body: { kind: 'handle', handle }, response: null, session: false })
  }
  if (meta.method === 'host.http.body_read') {
    const value = handles.get(meta.params.handle)
    if (value) { handles.delete(meta.params.handle); return result(meta.id, { eof: false, trailers: null }, value) }
    return result(meta.id, { eof: true, trailers: null })
  }
  if (meta.method === 'host.http.body_close') return result(meta.id, {})
  throw new Error(`Unhandled callback: ${meta.method}`)
}
const suspended = new Map(), callbacks = new Map()
function parse() {
  while (buffered.length >= 12) {
    const m = buffered.readUInt32BE(), p = Number(buffered.readBigUInt64BE(4)), total = 12 + m + p
    if (buffered.length < total) return
    const meta = JSON.parse(buffered.subarray(12, 12 + m).toString())
    const start = 12 + m + (meta.context_bytes ?? 0)
    const end = start + (meta.data_bytes ?? 0)
    assert.ok(end <= total)
    if (end > start) meta[meta.type === 'callback' ? 'params' : meta.type] = JSON.parse(buffered.subarray(start, end))
    const payload = buffered.subarray(end, total)
    buffered = buffered.subarray(total)
    if (meta.type === 'resume') {
      assert.equal(suspended.get(meta.id), meta.epoch)
      suspended.delete(meta.id)
      send({ type: 'resumed', id: meta.id, epoch: meta.epoch })
      continue
    }
    if (meta.type === 'suspend') {
      assert.ok(pending.has(meta.id) && !suspended.has(meta.id))
      suspended.set(meta.id, meta.epoch)
      continue
    }
    if (meta.type === 'callback_consumed') {
      assert.equal(callbacks.get(meta.id), meta.parent_id)
      callbacks.delete(meta.id)
      continue
    }
    if (meta.type === 'callback') callbacks.set(meta.id, meta.parent_id)
    if (meta.type === 'ready') { assert.equal(meta.protocol_version, 9); ready.resolve() }
    else if (meta.type === 'callback') callback(meta, payload).catch(e => { ready.reject(e); for (const x of pending.values()) x.reject(e) })
    else if (meta.type === 'result' || meta.type === 'error') {
      const waiter = pending.get(meta.id)
      if (waiter) { pending.delete(meta.id); meta.type === 'error' ? waiter.reject(new Error(JSON.stringify(meta.error))) : waiter.resolve({ result: meta.result, payload }) }
    }
  }
}
async function start() {
  buffered = Buffer.alloc(0); pending = new Map(); ready = Promise.withResolvers(); errors = ''; incarnation = `test_${Date.now()}`
  child = spawn(binary, [], { stdio: ['pipe', 'pipe', 'pipe'] })
  child.stdout.on('data', data => { buffered = Buffer.concat([buffered, data]); parse() })
  child.stderr.on('data', data => { errors += data }); child.on('error', e => ready.reject(e))
  child.on('exit', code => { if (code) { const e = new Error(`Plugin exited ${code}: ${errors}`); ready.reject(e); for (const w of pending.values()) w.reject(e) } })
  send({ type: 'hello', handshake: { protocol_version: 9, artifact_sha256: 'a'.repeat(64), plugin_id: pluginId, instance_id: 'test_instance', generation: 1, incarnation, configuration: peer?{}:{monitorUrl:'https://monitor.invalid',monitorToken:'M'.repeat(32)}, contributes: {
    management: { id: pluginId+'.management', version: 2, stages: ['management'] }, maintenance: { id: pluginId+'.maintenance', version: 1, stages: ['maintenance'] },
  } } })
  await Promise.race([ready.promise, new Promise((_, reject) => setTimeout(() => reject(new Error(`Handshake timeout: ${errors}`)), 10000).unref())])
}
async function stop() { const exited = new Promise(resolve => child.once('exit', resolve)); send({ type: 'shutdown' }); child.stdin.end(); await exited; assert.equal(suspended.size, 0); assert.equal(callbacks.size, 0) }
async function call(method, params = {}, payload = Buffer.alloc(0), stage = 'management') {
  const id = sequence += 2, waiter = Promise.withResolvers(); pending.set(id, waiter)
  send({ type: 'call', id, method, params, context: { call_id: id, instance_id: 'test_instance', generation: 1, incarnation, stage, timeout_ms: stage === 'registration' ? 5000 : 30000, resource_stream: false, resource_scope_id: `scope_${id}` } }, payload)
  return Promise.race([waiter.promise, new Promise((_, reject) => setTimeout(() => reject(new Error(`Call timeout ${method}: ${errors}`)), 10000).unref())])
}
async function request(path, body, query = '') {
  const reply = await call('management.handle', { method: body === undefined ? 'GET' : 'POST', path, query, content_type: body === undefined ? null : 'application/json', headers: [] }, body === undefined ? Buffer.alloc(0) : body)
  return { status: reply.result.status, value: JSON.parse(reply.payload.toString()) }
}
async function scan() { const s = records.get('scan'); if (s) s.value.nextAtMs = 0; return call('plugin.reconcile', {}, Buffer.alloc(0), 'maintenance') }
const passed = [], check = label => { passed.push(label); console.log(`PASS ${label}`) }
try {
  await start()
  const registrationReply = await call('management.register', {}, Buffer.alloc(0), 'registration')
  const registration = JSON.parse(registrationReply.payload.toString())
  if(peer){
    const summary=await request('api/ops-summary',undefined,'offset=0')
    assert.equal(summary.status,200)
    await stop()
    console.log(JSON.stringify({summary:summary.value,view:{pages:registration.pages,routes:registration.routes,target:{instanceId:peer,revision:1,artifactSha256:'d'.repeat(64)}}}))
    process.exit(0)
  }
  if(process.env.OPS_LINK){
    for(const [repo,name] of [['rs-reauth-manager','reauth-manager'],['cpr-jzjc','modeltrace-health']]){
      const path=fileURLToPath(new URL('../../'+repo+'/backend/target/debug/'+name,import.meta.url))
      linked.set(name,JSON.parse(execFileSync(process.execPath,[process.argv[1],path],{encoding:'utf8',env:{...process.env,OPS_PEER:name}})))
    }
  }
  assert.equal(registration.pages[0].entry, 'web/index.html'); assert.equal(registration.routes.length, 21)
  check('RPC v9 handshake and management registration')
  assert.equal((await request('api/capacity', undefined, 'page=0')).status, 400)
  const summary = await request('api/capacity', undefined, 'page=1')
  assert.deepEqual(summary.value, { total: 12, more: false, rows: [
    { id: 'test', five: 75, week: 40 }, { id: 'missing', five: null, week: null },
    { id: 'disabled', excluded: 'disabled' }, { id: 'unknown', excluded: 'plan' },
    { id: 'error', excluded: 'error' }, { id: 'external', excluded: 'unsupported' },
    { id: 'key', excluded: 'unsupported' }, { id: 'expired', excluded: 'authorization' },
    { id: 'limited', five: 0, week: 80 }, { id: 'exhausted', five: 0, week: 0 },
    { id: 'paused', five: 75, week: 40 },
  ] })
  check('Weekly exhaustion and missing weekly data gate five-hour capacity and exclusions expose only an ID and reason')
  const page = await request('api/accounts'); assert.equal(page.status, 200); assert.equal(page.value.accounts.length, 2); assert.equal(page.value.nextCursor, 'acct_002'); assert.equal(page.value.accounts[0].account.name, accounts[0].name)
  assert.equal(page.value.accounts[0].account.plan_type, 'team'); assert.equal(page.value.accounts[1].account.enabled, false)
  assert.ok(page.value.accounts.every(row=>!row.state.automatic))
  check('Pagination includes complete account ID and name')
  const freePage = await request('api/accounts', undefined, 'cursor=acct_006'); assert.equal(freePage.value.accounts.length, 1); assert.equal(freePage.value.accounts[0].account.account_id, 'acct_008')
  const mixedPage = await request('api/accounts', undefined, 'cursor=acct_005'); assert.equal(mixedPage.value.accounts.length, 0); assert.equal(mixedPage.value.nextCursor, 'acct_007')
  const paidAfterFree = await request('api/accounts', undefined, 'cursor='+mixedPage.value.nextCursor); assert.equal(paidAfterFree.value.accounts[0].account.plan_type, 'plus')
  check('RS plan type excludes Free despite team-like names and preserves empty-page pagination')
  const beforeFreeQueries = cardQueries, beforeFreePosts = posts.length
  for (const path of ['api/consume','api/refresh','api/policy']) { const blocked=await request(path,{accountId:'acct_006',creditId:'acct_006_early',automatic:true}); assert.equal(blocked.status,400) }
  assert.equal(posts.length,beforeFreePosts); assert.equal(cardQueries,beforeFreeQueries)
  check('Free cannot refresh cards, change automation policy or start redemption')
  await scan(); assert.equal(posts.length, 0); check('Automatic consumption is off by default')
  const op=await request('api/ops/overview')
  assert.ok(op.value.at, JSON.stringify(op.value))
  assert.equal(op.value.insights.windows.length,4)
  assert.equal(op.value.insights.resources.length,3)
  assert.ok(op.value.costSummary?.overall?.projectedTotal[1] > 0, JSON.stringify(op.value.costSummary))
  assert.ok(op.value.costSummary?.plans.some(p => p.plan === 'team' && p.exhausted.sampleCount === 1))
  assert.equal((await request('api/ops/accounts')).value.items.find(r=>r.id==='test').cost.usd, 30)
  if(process.env.OPS_LINK)for(const item of linked.values())assert.ok('cpu' in item.summary.metrics && 'rss' in item.summary.metrics)
  assert.equal((await request('api/ops/expiry',{accountId:'disabled'})).status,400)
  const expRes = await request('api/ops/expiry',{accountId:'test'})
  assert.equal(expRes.status,200)
  assert.equal(expRes.value.expires,1798761600000)
  assert.equal(expRes.value.subscription.graceEndsAt,Date.parse('2027-01-05T08:00:00+08:00'))
  assert.equal(expRes.value.subscription.isDelinquent,true)
  assert.equal(expRes.value.subscription.observedAt,Date.parse('2027-01-01T04:00:00Z'))
  assert.equal(JSON.stringify(expRes.value).includes('sub_secret_should_not_leak'),false)
  assert.equal(JSON.stringify(records.get('ops/ops/subscription-dates')).includes('sub_secret_should_not_leak'),false)
  const accItem = (await request('api/ops/accounts')).value.items.find(r=>r.id==='test')
  assert.equal(accItem.expires,1798761600000)
  assert.equal(accItem.subscription.graceEndsAt,Date.parse('2027-01-05T08:00:00+08:00'))
  const accDetail = (await request('api/ops/account',undefined,'id=test')).value.row
  assert.equal(accDetail.subscription.graceEndsAt,Date.parse('2027-01-05T08:00:00+08:00'))
  const queuesRes = await request('api/ops/queues')
  assert.equal(queuesRes.status,200)
  assert.equal(queuesRes.value.ordinaryWaiting,2)
  assert.equal(queuesRes.value.reservedInFlight,1)
  check('Process metrics, SDK subscription grace deadline without upstream leak, and live queues')
  const today=Math.floor((op.value.at+28800000)/86400000)
  const dailyKey=d=>'ops/ops/daily/'+d%180
  records.set(dailyKey(today-1),{version:1,schema_version:1,value:{day:today-1,samples:287,usage:[12.54,0],latest:{private:'not public'}}})
  records.set(dailyKey(today-2),{version:1,schema_version:1,value:{day:today-182,samples:288,usage:[1,2]}})
  const daily=(await request('api/ops/daily',undefined,'start='+(today-2)+'&count=3')).value.items
  assert.deepEqual(daily.map(x=>x.day),[today-1,today])
  assert.deepEqual(daily[0].usage,[12.54,0])
  assert.equal(daily[1].usage,null)
  assert.ok(!('latest' in daily[0]))
  assert.equal((await request('api/ops/daily',undefined,'start='+today+'&count=32')).status,400)
  check('Daily usage skips stale slots, distinguishes zero from missing samples and bounds reads')
  assert.equal(op.value.summary.degraded,1)
  assert.equal(op.value.summary.eligible,5)
  assert.deepEqual(op.value.summary.balance,[1.5,1.6])
  assert.ok(Math.abs(op.value.summary.adjusted[0]-0.75)<1e-8)
  assert.equal(JSON.stringify(op.value).includes('private'),false)
  const detail=await request('api/ops/account',undefined,'id=test')
  assert.equal(detail.value.row.quality.verdict,'degraded')
  assert.equal((await request('api/ops/accounts')).value.total,11)
  assert.equal((await request('api/ops/calendar')).value.items.length,11)
  assert.equal((await request('api/ops/forecast')).value.forecast.points.length,0)
  assert.equal((await request('api/ops/action',{kind:'quality',accountId:'test',requestId:'invalid',confirmed:false})).status,400)
  check('Operations snapshot combines real routes and rejects unconfirmed actions')
  const saved = await request('api/settings' , { value: { automatic: true, checkIntervalSeconds: 30, cardsRefreshSeconds: 3600, batchSize: 20 }, expectedVersion: null }); assert.equal(saved.status, 200)
  const conflict = await request('api/settings', { value: saved.value.value, expectedVersion: null }); assert.equal(conflict.status, 409); check('Settings reject stale writers')
  const automatic = enabled => request('api/automatic',{enabled,expectedVersion:records.get('settings')?.version??null})
  let policyResult=await request('api/policy',{accountId:'acct_003',automatic:false,expectedVersion:records.get('settings').version});assert.equal(policyResult.status,200);assert.equal(policyResult.value.state.automatic,false)
  let policyPage=await request('api/accounts',undefined,'cursor=acct_002');assert.equal(policyPage.value.accounts[0].state.automatic,false);assert.equal(policyPage.value.accounts[1].state.automatic,true)
  check('Per-account changes preserve other automatic selections')
  let changedSettings=await request('api/settings',{value:{...saved.value.value,checkIntervalSeconds:60},expectedVersion:records.get('settings').version});assert.equal(changedSettings.status,200)
  policyPage=await request('api/accounts',undefined,'cursor=acct_002');assert.equal(policyPage.value.accounts[0].state.automatic,false)
  check('Inline parameter saves preserve account exclusions')
  let off=await automatic(false);assert.equal(off.status,200);policyPage=await request('api/accounts');assert.ok(policyPage.value.accounts.every(row=>!row.state.automatic))
  await stop();await start();policyPage=await request('api/accounts');assert.ok(policyPage.value.accounts.every(row=>!row.state.automatic))
  check('Master off clears effective account switches and survives restart')
  policyResult=await request('api/policy',{accountId:'acct_003',automatic:true,expectedVersion:records.get('settings').version});assert.equal(policyResult.value.value.automatic,true)
  policyPage=await request('api/accounts');assert.ok(policyPage.value.accounts.every(row=>!row.state.automatic));policyPage=await request('api/accounts',undefined,'cursor=acct_002');assert.equal(policyPage.value.accounts[0].state.automatic,true);assert.equal(policyPage.value.accounts[1].state.automatic,false)
  check('Enabling one account while master is off enables only that account')
  let on=await automatic(true);assert.equal(on.status,200);policyPage=await request('api/accounts');assert.equal(policyPage.value.accounts[0].state.automatic,true);assert.equal(policyPage.value.accounts[1].state.automatic,false)
  check('Master on selects applicable accounts while paused accounts remain off')
  failSelectionWrite=true;off=await automatic(false);assert.equal(off.status,400);assert.equal(records.get('settings').value.automatic,false);policyPage=await request('api/accounts');assert.ok(policyPage.value.accounts.every(row=>!row.state.automatic))
  check('Failure clearing selections cannot reopen an already disabled master gate')
  on=await automatic(true);assert.equal(on.status,200)
  const scanState=records.get('scan');scanState.value.cursor='acct_005';scanState.value.nextAtMs=0;const beforeFreeScan=cardQueries;quotas.set('acct_006',quota('acct_006',100));quotas.set('acct_007',quota('acct_007',100));await scan();assert.equal(cardQueries,beforeFreeScan);assert.equal(posts.length,0)
  check('Background scan skips Free even when a weekly limit exists')
  records.get('scan').value.cursor = null; quotas.set('acct_001', quota('acct_001', 100)); quotas.set('acct_002', quota('acct_002', 100))
  await scan(); assert.equal(posts.length, 1); assert.equal(posts[0].creditId, 'acct_001_early'); assert.ok(refreshCalls.includes('acct_001')); assert.equal(accounts[1].enabled, false)
  check('Fresh weekly exhaustion redeems earliest expiry and preserves pause state')
  records.get('account/acct_001').value.awaitingRecovery = true; records.get('account/acct_001').value.lastAttemptAtMs = Date.now() - 120000
  records.get('scan').value.cursor = null; quotas.set('acct_001', quota('acct_001', 100)); await scan(); assert.equal(posts.length, 1)
  check('A reset awaiting recovery cannot consume another card')
  records.get('account/acct_001').value.awaitingRecovery = false
  records.get('scan').value.cursor = null; quotas.set('acct_001', quota('acct_001', 100, 'review:604800s')); await scan(); assert.equal(posts.length, 1)
  check('Model-specific weekly limits and disabled accounts do not redeem')
  quotas.set('acct_001', quota('acct_001', 100, 'codex:18000s', 18000)); records.get('scan').value.cursor = null; await scan(); assert.equal(posts.length, 1)
  check('Five-hour exhaustion does not trigger weekly redemption')
  quotas.set('acct_003', quota('acct_003', 100)); records.get('scan').value.cursor = 'acct_002'; activeMode = 'recovered'; await scan(); assert.equal(posts.length, 1); activeMode = 'normal'
  check('Cached exhaustion is skipped when upstream has recovered')
  activeMode = 'downgraded';const downgradePosts=posts.length;const downgrade=await request('api/consume',{accountId:'acct_003',creditId:'acct_003_early'});assert.equal(downgrade.status,400);assert.equal(posts.length,downgradePosts);assert.equal(records.get('account/acct_003')?.value.pending??null,null);accounts[2].plan='team';activeMode='normal'
  check('A downgrade observed during refresh blocks consumption')
  consumeMode = 'uncertain'; const unknown = await request('api/consume', { accountId: 'acct_004', creditId: 'acct_004_early' }); assert.equal(unknown.status, 200); assert.ok(unknown.value.state.pending)
  const count = posts.length, original = posts.at(-1).redeemRequestId
  const duplicate = await request('api/consume', { accountId: 'acct_004', creditId: 'acct_004_late' }); assert.equal(duplicate.status, 400); assert.equal(posts.length, count)
  check('Unknown result blocks a new card operation')
  accounts[3].plan='free';const downgradedPending=await request('api/accounts',undefined,'cursor=acct_002');assert.ok(!downgradedPending.value.accounts.some(r=>r.account.account_id==='acct_004'));assert.equal(downgradedPending.value.excludedPending[0].state.pending.requestId,original)
  check('Downgraded Free leaves the active list but retains an unresolved original request')
  await stop(); await start(); consumeMode = 'already_redeemed'
  const retry = await request('api/retry', { accountId: 'acct_004', requestId: original }); assert.equal(retry.status, 200); assert.equal(posts.at(-1).redeemRequestId, original); assert.equal(retry.value.state.pending, null); assert.equal(retry.value.state.history[0].code, 'already_redeemed')
  check('Process restart retry reuses the durable original UUID')
  assert.equal(accounts[3].plan,'free');check('An existing uncertain operation can be confirmed after plan downgrade')
  consumeMode = 'invalid'; const invalid = await request('api/consume', { accountId: 'acct_005', creditId: 'acct_005_early' }); assert.ok(invalid.value.state.pending)
  check('HTTP success without a semantic result remains uncertain')
  consumeMode = 'unexpected_code'
  const unexpected = await request('api/retry', { accountId: 'acct_005', requestId: invalid.value.state.pending.requestId }); assert.ok(unexpected.value.state.pending)
  check('Unrecognized upstream result does not clear pending operation')
  consumeMode='reset';on=await automatic(true);assert.equal(on.status,200);records.get('account/acct_001').value.awaitingRecovery=false;records.get('account/acct_001').value.lastAttemptAtMs=Date.now()-120000;quotas.set('acct_001',quota('acct_001',100));records.get('scan').value.cursor=null;activeMode='automation_off';const beforeOffDuringRefresh=posts.length;await scan();assert.equal(posts.length,beforeOffDuringRefresh);assert.equal(records.get('settings').value.automatic,false);activeMode='normal'
  check('Master off observed during upstream refresh prevents a pending automatic redemption')
  assert.ok(!reads.includes('host.auth.get')); assert.ok(!reads.includes('host.auth.save')); check('No credentials are read or account settings modified')
  const cfg=(await request('api/ops/settings')).value
  assert.equal(cfg.value.enabled,false)
  const settingsBody={value:{...cfg.value,enabled:true},version:cfg.version}
  assert.equal((await request('api/ops/settings',settingsBody)).status,200)
  assert.equal((await request('api/ops/settings',settingsBody)).status,400)
  const tick=()=>call('plugin.reconcile',{},Buffer.alloc(0),'maintenance')
  records.get('scan').value.nextAtMs=Date.now()+86400000
  await tick()
  const state=()=>records.get('ops/ops/status').value
  assert.equal(state().attempt,1)
  state().retry=0
  await tick()
  assert.equal(state().synced,op.value.at)
  assert.equal(sendCount,2)
  if(process.env.OPS_FIXTURE)console.log('SNAPSHOT '+JSON.stringify(monitorPayload))
  check('Monitor receives only aggregates, failed delivery retries, stale settings rejected')
  for(large of [47,100,500,1000]){
    state().snap.at-=310000
    const start=performance.now()
    await tick()
    const collected=performance.now()
    const v=(await request('api/ops/overview')).value
    assert.deepEqual(v.summary.sources,[true,true]);assert.equal(v.summary.total,large)
    assert.equal(v.summary.balance[0],large*0.75)
    const seen=new Set()
    rowPartReads=0
    for(let offset=0;offset<large;offset+=100){
      const rows=(await request('api/ops/accounts',undefined,'offset='+offset+'&at='+v.at)).value.items
      for(const r of rows)seen.add(r.id)
    }
    assert.equal(seen.size,large)
    assert.equal(rowPartReads,state().parts, "one snapshot read per full pagination")
    console.log('BENCH',large,'sample_ms',Math.round(collected-start),'read_ms',Math.round(performance.now()-collected))
  }
  check('47/100/500/1000 accounts with all pages joined')
  rowPartReads=0
  const pageAt = state().snap.at
  const readPage = offset => request('api/ops/accounts',undefined,'at='+pageAt+'&offset='+offset)
  await readPage(0)
  assert.equal(rowPartReads,state().parts,'last page released the previous cache')
  records.get('ops/ops/status').version++
  await readPage(100)
  assert.equal(rowPartReads,2*state().parts,'new state revision invalidates the cache')
  await readPage(200)
  assert.equal(rowPartReads,2*state().parts,'same revision reuses the cached snapshot')
  check('Pagination releases completed reads and respects state revision changes')
  const action=(kind,accountId,requestId=crypto.randomUUID())=>request('api/ops/action',{kind,accountId,requestId,confirmed:true})
  const ref=crypto.randomUUID()
  assert.equal((await action('auth','acct_003',ref)).status,200)
  assert.equal((await action('auth','acct_003',ref)).status,400)
  assert.equal((await action('quality','acct_008')).status,200)
  assert.equal(opsActions,2)
  assert.equal((await action('refresh','acct_005')).status,200)
  check('Single-account action guard, confirmation handoff, mock quality queue and read refresh')
  unavailable=true
  for(let i=0;i<2;i++){state().snap.at-=310000;await tick()}
  const offline=(await request('api/ops/overview')).value
  assert.deepEqual(offline.summary.adjusted,[null,null])
  assert.ok(offline.alerts.some(a=>a.kind==='source'))
  assert.equal(offline.summary.balance[0],750)
  duplicatePage=true;state().snap.at-=310000;await tick()
  const failed=(await request('api/ops/overview')).value
  assert.ok(failed.failedAt>0);assert.equal(failed.summary.total,1000)
  check('Unavailable peers and repeated account page retain last known snapshot without inventing quality totals')
  const expiredAt = Date.now() - 1000
  quotas.set('acct_001', { schema_version: 1, account_id: 'acct_001', observed_at_ms: expiredAt, windows: [
    { key: 'codex:18000s', window_seconds: 18000, used_percent: 15, reset_at_ms: expiredAt },
    { key: 'codex:604800s', window_seconds: 604800, used_percent: 25, reset_at_ms: stamp + 86400000 },
  ] })
  quotas.set('acct_002', { schema_version: 1, account_id: 'acct_002', observed_at_ms: expiredAt, windows: [
    { key: 'codex:18000s', window_seconds: 18000, used_percent: 15, reset_at_ms: expiredAt },
    { key: 'codex:604800s', window_seconds: 604800, used_percent: 25, reset_at_ms: stamp + 86400000 },
  ] })
  records.get('account/acct_001').value.cardsCheckedAtMs = null
  records.get('account/acct_002').value.cardsCheckedAtMs = null
  records.get('scan').value.cursor = null
  const beforeAutoRefresh = refreshCalls.length
  const beforeCardCheck = cardQueries
  await scan()
  assert.equal(cardQueries, beforeCardCheck + 1)
  assert.equal(refreshCalls.length, beforeAutoRefresh)
  records.get('scan').value.cursor = null
  await scan()
  assert.deepEqual(refreshCalls.slice(beforeAutoRefresh), ['acct_001'])
  records.get('scan').value.cursor = null
  await scan()
  assert.equal(refreshCalls.length, beforeAutoRefresh + 1)
  check('Reconcile alternates card checks and expired quota auto-refresh without starvation and skips disabled accounts')
  quotas.set('acct_003', { schema_version: 1, account_id: 'acct_003', observed_at_ms: expiredAt, windows: [
    { key: 'codex:18000s', window_seconds: 18000, used_percent: 15, reset_at_ms: expiredAt },
    { key: 'codex:604800s', window_seconds: 604800, used_percent: 25, reset_at_ms: stamp + 86400000 },
  ] })
  records.get('account/acct_003').value.error = null
  records.get('scan').value.cursor = 'acct_002'
  activeMode = 'refresh_error'
  const beforeErrRefresh = refreshCalls.length
  await scan()
  assert.deepEqual(refreshCalls.slice(beforeErrRefresh), ['acct_003'])
  assert.match(records.get('account/acct_003').value.error, /过期额度自动刷新失败/)
  records.get('scan').value.cursor = 'acct_002'
  await scan()
  assert.equal(refreshCalls.length, beforeErrRefresh + 1)
  activeMode = 'normal'
  check('Failed auto-refresh records a visible error and backs off without retrying immediately')
  await stop(); console.log(JSON.stringify({ passed: passed.length, tests: passed, mockRedemptions: posts.length, productionRequests: 0 }, null, 2))
} catch (e) { child?.kill(); console.error(e); process.exitCode = 1 }
