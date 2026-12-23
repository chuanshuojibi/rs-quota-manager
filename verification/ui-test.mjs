import assert from 'node:assert/strict'
import { fileURLToPath } from 'node:url'
import { createServer } from '../frontend/node_modules/vite/dist/node/index.js'
const { chromium } = await import(process.env.PLAYWRIGHT_MODULE || 'playwright')
const server = await createServer({
  root: fileURLToPath(new URL('../frontend', import.meta.url)),
  server: { host: '127.0.0.1', port: 0, hmr: false },
})
const browser = await chromium.launch()
try {
  await server.listen()
  for (const [width, theme] of [[390, 'dark'],[768,'light'], [1440, 'light'],[2560,'dark']]) {
    const page = await browser.newPage({ viewport: { width, height: 900 } })
    const errors = []
    page.on('pageerror', error => errors.push(error.message))
    await page.route('**/*', route => new URL(route.request().url()).hostname === '127.0.0.1' ? route.continue() : route.abort())
    await page.goto(server.resolvedUrls.local[0] + '?theme=' + theme)
    const tab=name=>page.getByRole('button',{name,exact:true}).first().click({timeout:4000})
    await page.locator('.graph').waitFor({timeout:8000})
    assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1),true)
    if(process.env.UI_SHOTS)await page.screenshot({path:process.env.UI_SHOTS+'/ops-'+width+'.png',fullPage:true})
    const card=page.locator('.forecast')
    const capture=async tag=>{if(process.env.UI_SHOTS)await card.screenshot({path:process.env.UI_SHOTS+'/forecast-'+tag+'-'+width+'.png'})}
    await capture('normal')
    if(width<768) {
      const footer=await card.locator('footer').boundingBox()
      assert.ok(footer.y+footer.height <= (await card.locator('.fc-meta').boundingBox()).y)
    }
    assert.match(await card.innerText(),/容量充裕/)
    const min=card.locator('.fc-min').last()
    await min.click()
    assert.equal(await min.getAttribute('aria-pressed'),'true')
    const readout=card.locator(width<768?'.fc-mobile':'.fc-tip')
    assert.match(await readout.innerText(),/5h/)
    const slider=card.getByRole('slider')
    assert.equal(await slider.locator('.fc-curve').count(),2)
    assert.match(await slider.locator('.fc-curve').first().getAttribute('d'),/C/)
    const box=await slider.boundingBox()
    const svg=await slider.locator('svg').boundingBox()
    assert.ok(Math.abs(box.height-svg.height)<1 && Math.abs(box.width-svg.width)<1)
    const line=await slider.locator('svg path').first().boundingBox()
    assert.ok(Math.abs(box.width-line.width)<2,JSON.stringify({box,line}))
    await slider.hover({position:{x:box.width*95/96,y:box.height/2}})
    assert.equal(await slider.getAttribute('aria-valuenow'),'95','moving onto the pinned trough retains its reading')
    await slider.hover({position:{x:box.width/2,y:box.height/2}})
    assert.equal(await slider.getAttribute('aria-valuenow'),'48')
    await slider.press('Home')
    await slider.press('ArrowRight')
    assert.equal(await slider.getAttribute('aria-valuenow'),'1')
    await slider.press('Escape')
    const legend=card.getByRole('button',{name:'周限 余额',exact:true})
    await legend.click()
    assert.equal(await legend.getAttribute('aria-pressed'),'true')
    await legend.click()
    await tab('容量分析')
    assert.equal(await page.locator('.graph').count(),2)
    assert.equal(await page.locator('.graph .fc-curve').count(),4)
    await tab('恢复日历')
    assert.equal(await page.locator('.ops details').count(),8)
    await tab('异常中心')
    if(width===390){
      await page.evaluate(()=>{
        const bridge=window.codexProxyPlugin
        const original=bridge.request.bind(bridge)
        bridge.request=async input=>{
          const res=await original(input)
          if(input.path==='api/ops/events' && input.query==='offset=1'){
            await new Promise(resolve=>{window.releaseOldDay=resolve})
            res.body=new TextEncoder().encode('{"items":[]}').buffer
          }
          return res
        }
      })
      const date=page.getByLabel('事件日期')
      await date.selectOption('1')
      await page.waitForFunction(()=>!!window.releaseOldDay)
      await date.selectOption('0')
      const events=page.locator('.ops section').last().locator('button')
      await events.first().waitFor({timeout:2000})
      await page.evaluate(()=>window.releaseOldDay())
      await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))))
      assert.equal(await events.count(),1,'late events must not overwrite current date')
    }
    await page.locator('.ops section').last().locator('button').first().click({timeout:3000})
    await page.getByText('账号健康档案').first().waitFor({timeout:3000})
    await tab('重新授权')
    await page.getByText('确认执行').first().waitFor({timeout:2000})
    await tab('取消')
    await tab('关闭档案')
    await tab('设置')
    await tab('保存设置')
    await page.getByText(/已保存/).first().waitFor({timeout:3000})
    await tab('运维总览')
    await page.locator('.ops .metric').first().click()
    await page.getByLabel('清除筛选',{exact:true}).click()
    const count = page.locator('.result-count')
    await count.getByText(/匹配 [1-9]/).waitFor({ timeout: 15000 })
    const summary = page.getByRole('status', { name: '订阅剩余额度' })
    await summary.getByText(/^参与统计 /).waitFor()
    const original = await summary.innerText()
    assert.match(original, /参与统计 38 个 · 排除 2 个/)
    assert.match(original, /缺少 1 个/)
    await summary.locator('summary').click()
    const details = await summary.locator('ul').innerText()
    assert.match(details, /已停用/)
    assert.match(details, /非 OpenAI OAuth 账号/)
    assert.match(details, /5 小时缺少有效快照/)
    await summary.locator('summary').click()
    assert.deepEqual(await summary.locator('b').allTextContents(), ['25.55', '18.37'])
    if (process.env.UI_SHOTS) await page.screenshot({ path: process.env.UI_SHOTS + '/capacity-' + width + '.png' })
    const initial = await count.innerText()
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth + 1), true)
    await page.getByLabel('搜索账号', { exact: true }).fill('sample3@example.com')
    await page.getByText(/匹配 1 个 ·/).waitFor()
    assert.equal(await summary.innerText(), original)
    await page.getByLabel('清除筛选', { exact: true }).click()
    assert.equal(await count.innerText(), initial)
    await page.getByLabel('账号排序', { exact: true }).click()
    await page.getByRole('option', { name: '按卡片到期' }).click()
    assert.equal(await count.innerText(), initial)
    for(const [scenario,label] of [['gap','预计出现缺口'],['tight','余量偏紧'],['cold','采集中']]){
      await page.goto(server.resolvedUrls.local[0]+'?theme='+theme+'&forecast='+scenario)
      await card.getByText(label,{exact:true}).waitFor({timeout:4000})
      assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1),true)
      if(scenario==='gap')assert.match(await card.innerText(),/165 分钟/)
      await capture(scenario)
      if(scenario==='gap'){
        await card.locator('.fc-min').first().click()
        assert.equal(await card.locator('.fc-min[aria-pressed=true]').count(),1)
        await card.locator('.fc-min').last().click()
        assert.equal(await card.locator('.fc-min').last().getAttribute('aria-pressed'),'true')
        assert.equal(await card.getByRole('slider').getAttribute('aria-valuenow'),'43')
      }
    }
    assert.deepEqual(errors, [])
    await page.close()
    console.log('PASS', width, theme, initial)
  }
} finally {
  await browser.close()
  await server.close()
}
