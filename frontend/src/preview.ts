import type { Row, Settings, State } from './types'
import { isAutomaticEligible, isFree } from './format'
import { applyTheme, createTheme } from '@codex-proxy/ui/theme'

export function installPreview() {
  if (window.codexProxyPlugin) return
  const theme = new URLSearchParams(location.search).get('theme') === 'dark' ? 'dark' : 'light'
  applyTheme(document.documentElement, createTheme({ scheme: theme }))
  const stamp = Date.now()
  const state = (): State => ({ automatic: true, cards: null, cardsObservedAtMs: stamp, cardsCheckedAtMs: stamp, error: null, pending: null, awaitingRecovery: false, lastAttemptAtMs: null, history: [] })
  const rows: Row[] = Array.from({ length: 43 }, (_, i) => ({
    account: { account_id: `acct_preview_${String(i + 1).padStart(3, '0')}`, provider_id: i === 42 ? 'xai' : 'openai', name: `team+sample${i + 1}@example.com+2026/10/28+workspace3+region-a`, email: `sample${i + 1}@example.com`, enabled: i !== 7, authentication_kind: i === 42 ? 'api_key' : 'oauth', plan_type: i === 0 || i === 5 || i === 40 ? 'free' : i === 41 ? 'plus' : i === 10 ? 'pro' : 'team' },
    quota: i === 42 ? null : { account_id: `acct_preview_${String(i + 1).padStart(3, '0')}`, observed_at_ms: stamp - 40000, windows: [{ key: 'codex:604800s', window_seconds: 604800, used_percent: i % 7 === 0 ? 100 : (i * 13 + 22) % 98, reset_at_ms: stamp + (i + 1) * 7200000 }] },
    state: { ...state(), cards: i === 41 ? null : { availableCount: i % 3, credits: Array.from({ length: i % 3 }, (_, n) => ({ id: `card_${i}_${n}`, status: 'available', title: 'Full reset (Weekly + 5 hr)', expiresAt: new Date(stamp + (n + 1) * 86400000 * 6).toISOString(), expiresAtDisplay: null, resetType: 'full' })) } },
  }))
  rows[2]!.state.pending = { requestId: 'c85eac15-2fde-4d55-92bd-f328f272f40b', creditId: 'card_2_0', startedAtMs: stamp - 20000, automatic: false }
  rows[2]!.state.error = '消费结果待确认，自动使用已暂停'
  let settings: Settings = { automatic: false, checkIntervalSeconds: 30, cardsRefreshSeconds: 3600, batchSize: 20 }
  let version: number | null = null
  const view = (row: Row): Row => ({ ...row, state: { ...row.state, automatic: settings.automatic && row.state.automatic && isAutomaticEligible(row) } })
  const encode = (body: unknown, status = 200) => ({ status, contentType: 'application/json', body: new TextEncoder().encode(JSON.stringify(body)).buffer as ArrayBuffer })
  window.codexProxyPlugin = {
    version: 2, theme,
    async request(input) {
      const data = input.body ? JSON.parse(input.body) : {}
      if(input.path.startsWith('api/ops/')){
        const h=3600000
        const items=rows.filter(r=>!isFree(r)).map((r,i)=>{
          const w=r.quota?.windows[0]
          return {id:r.account.account_id,expires:stamp+(i+1)*h*16,subscription:i%3===0?{expiresAt:stamp+(i+1)*h*16,graceEndsAt:stamp+(i+1)*h*12,isActive:true,isDelinquent:i===0,willRenew:false,observedAt:stamp-h}:null,reason:!r.account.enabled?'disabled':!w?'unsupported':null,status:'normal',groups:['默认分组'],observed:stamp-40000,
          auth:null,quality:i===3?{verdict:'degraded',at:stamp-h,method:'指纹'}:i<30?{verdict:'no_match',at:stamp-h}:null,
          raw:[i===0?null:i===1?0:1-i%80/100,w?1-(w.used_percent??0)/100:null],reset:[stamp+(i+1)*420000,w?.reset_at_ms],cards:r.state.cards?.availableCount}
        })
        const valid=items.filter(r=>!r.reason)
        const sum=(k:number,adjust=false)=>valid.filter(r=>!adjust||r.quality?.verdict!=='degraded').reduce((n,r)=>n+(r.raw[1]?r.raw[k]||0:0),0)
        const scenario=new URLSearchParams(location.search).get('forecast')
        const curve=(t:number)=>Array.from({length:97},(_,i)=>({at:t+i*h/4,balance:[sum(0)-i*.23+Math.floor(i/14)*2.2,sum(1)-i*.14+Math.floor(i/24)*2.4],unmet:[0,0]}))
        switch(input.path.slice(8)){
          case 'daily':{
            const params=new URLSearchParams(input.query), start=Number(params.get('start')), today=Math.floor((stamp+8*h)/(24*h))
            return encode({items:Array.from({length:Number(params.get('count'))},(_,i)=>start+i).filter(day=>day<=today&&day>=today-179&&day%17!==0).map(day=>({day,at:day===today?stamp:null,samples:day===today?117:284,usage:[(day*13%19)+.23,(day*7%13)+.41]}))})
          }
          case 'overview':return encode({version:1,insights:{ms:83,resources:[{cpu:0.12,rss:13500321},{cpu:0.04,rss:17520000},{cpu:0.33,rss:33200000}],windows:[1,6,24,168].map(hours=>({hours,used:[hours*.8,hours*.42],duration:hours*h,mae:[.31,.22],samples:hours*12}))},at:stamp,ok:[stamp,stamp],errors:[],alerts:[{kind:'quality',level:2,count:1,at:stamp-h},{kind:'coverage',level:1,count:1,at:stamp-1800000}],summary:{
            total:items.length,eligible:valid.length,ready:valid.filter(r=>r.raw[0]&&r.raw[1]&&r.quality?.verdict!=='degraded').length,exhausted:valid.filter(r=>!r.raw[1]).length,
            auth:0,degraded:1,checked:30,missing:1,balance:[sum(0),sum(1)],adjusted:[sum(0,true),sum(1,true)],sources:[true,true],coverage:37/38}})
          case 'accounts':return encode({total:items.length,items})
          case 'account':return encode({events:[{label:'额度已恢复',at:stamp-h}]})
          case 'forecast':{
            const points=curve(stamp).map((p,i)=>{
              const gap=scenario==='gap'
              const week=gap?Math.max(0,sum(1)-i*.43)+(i>=54?Math.max(0,12-(i-54)*.16):0):scenario==='tight'?sum(1)-.18*i:p.balance[1]
              return {...p,balance:[week?p.balance[0]:0,week],
                recovered:[gap&&i===54?p.balance[0]:i&&i%14===0&&week?2.2:0,gap?(i===54?12:0):!scenario&&i&&i%24===0?2.4:0],
                unmet:gap?[.23,.43].map(x=>x*Math.max(0,Math.min(54,i)-43)):[0,0]}
            })
            return encode({forecast:{points:scenario==='cold'?[]:points,threshold:2,rate:[.92,.56],hours:scenario==='cold'?0.5:24,minimum:[0,1].map(k=>Math.min(...points.map(p=>p.balance[k])))},history:curve(stamp-24*h)})
          }
          case 'settings':return encode({configured:false,version:null,value:data.value||{enabled:false,low:3,critical:1,forecast:2,burst:3,coverage:.9}})
          case 'expiry':return encode({expires:stamp+24*h,subscription:{expiresAt:stamp+24*h,graceEndsAt:stamp+48*h,isActive:true,isDelinquent:true,willRenew:false,observedAt:stamp}})
          case 'queues':return encode({at:stamp,accountCount:valid.length,ordinaryWaiting:2,ordinaryInFlight:7,reservedWaiting:0,reservedInFlight:1,unknownCount:0,active:[]})
          case 'events':return encode({items:[{id:items[3].id,at:stamp-h,label:'确认降智'}]})
          case 'action':return encode({ok:true})
        }
      }
      if (input.path === 'api/capacity') {
        const items = new URLSearchParams(location.search).has('empty') ? [] : rows
          .filter(row => !isFree(row))
          .map((row, i) => {
            const id = row.account.account_id
            if (!row.account.enabled) return { id, excluded: 'disabled' }
            if (row.account.provider_id !== 'openai') return { id, excluded: 'unsupported' }
            return { id, five: i === 0 ? null : i === 1 ? 0 : 100 - i % 80, week: 100 - row.quota!.windows[0]!.used_percent! }
          })
        return encode({ rows: items, total: items.length, more: false })
      }
      if (input.path === 'api/settings') {
        if (input.method === 'POST') { if (data.expectedVersion !== version) return encode({ error: { message: '设置已更新，请重新加载' } }, 409); settings = data.value; version = (version ?? 0) + 1 }
        return encode({ value: settings, version, scan: { checkedAtMs: stamp } })
      }
      if (input.path === 'api/automatic') {
        if (data.expectedVersion !== version) return encode({ error: { message: '自动设置已更新，请重新加载' } }, 409)
        settings.automatic = data.enabled; version = (version ?? 0) + 1
        for (const row of rows) row.state.automatic = data.enabled && isAutomaticEligible(row)
        return encode({ value: settings, version })
      }
      if (input.path === 'api/accounts') {
        const cursor = new URLSearchParams(input.query).get('cursor'), start = cursor ? rows.findIndex(r => r.account.account_id === cursor) + 1 : 0
        const page = new URLSearchParams(location.search).get('empty') ? [] : rows.slice(start, start + 30)
        return encode({ accounts: page.filter(r => !isFree(r)).map(view), excludedPending: page.filter(r => isFree(r) && r.state.pending).map(view), nextCursor: start + 30 < rows.length && page.length ? page.at(-1)!.account.account_id : null, generatedAtMs: Date.now() })
      }
      const row = rows.find(r => r.account.account_id === data.accountId)
      if (!row) return encode({ error: { message: '账号不存在' } }, 400)
      if (input.path === 'api/policy') {
        if (data.expectedVersion !== version) return encode({ error: { message: '自动设置已更新，请重新加载' } }, 409)
        if (data.automatic && !settings.automatic) { for (const current of rows) current.state.automatic = false; settings.automatic = true; version = (version ?? 0) + 1 }
        row.state.automatic = data.automatic
        return encode({ state: view(row).state, value: settings, version })
      }
      else if (input.path === 'api/refresh') row.state.cardsObservedAtMs = Date.now()
      else if (input.path === 'api/consume' || input.path === 'api/retry') {
        const creditId = data.creditId ?? row.state.pending?.creditId
        row.state.pending = null; row.state.error = null
        row.state.cards!.availableCount = Math.max(0, row.state.cards!.availableCount - 1)
        row.state.cards!.credits = row.state.cards!.credits.filter(c => c.id !== creditId)
        row.quota!.windows[0]!.used_percent = 0
        row.state.history.unshift({ atMs: Date.now(), creditId: data.creditId ?? null, requestId: data.requestId ?? 'preview-operation', automatic: false, code: 'reset' })
      }
      return encode({ state: view(row).state, quota: row.quota })
    },
  }
}
