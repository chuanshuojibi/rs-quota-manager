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
  for (const [width, theme] of [[390, 'dark'], [1440, 'light']]) {
    const page = await browser.newPage({ viewport: { width, height: 900 } })
    const errors = []
    page.on('pageerror', error => errors.push(error.message))
    await page.route('**/*', route => new URL(route.request().url()).hostname === '127.0.0.1' ? route.continue() : route.abort())
    await page.goto(server.resolvedUrls.local[0] + '?theme=' + theme)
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
    assert.deepEqual(errors, [])
    await page.close()
    console.log('PASS', width, theme, initial)
  }
} finally {
  await browser.close()
  await server.close()
}
