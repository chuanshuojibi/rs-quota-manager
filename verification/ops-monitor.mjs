// 真实周限插件的模拟宿主输出 → 本地内存数据库 → Chromium 只读会话
import { execFileSync, spawn } from 'node:child_process'
import { randomUUID } from 'node:crypto'
import { createServer } from 'node:net'
import { once } from 'node:events'
import assert from 'node:assert/strict'
const { chromium } = await import(process.env.PLAYWRIGHT_MODULE || 'playwright')
const bin = 'muse-monitor/target/release/muse-monitor'
const log = execFileSync(
  process.execPath,
  ['verification/protocol-test.mjs', 'backend/target/release/quota-manager'],
  { env: { ...process.env, OPS_FIXTURE: '1' }, encoding: 'utf8' },
)
const snap = JSON.parse(
  log
    .split('\n')
    .find((s) => s.startsWith('SNAPSHOT '))
    .slice(9),
)
const password = randomUUID(),
  token = randomUUID()
const hash = execFileSync(bin, ['hash-password'], { input: password, encoding: 'utf8' }).trim()
const socket = createServer().listen(0, '127.0.0.1')
await once(socket, 'listening')
const bind = '127.0.0.1:' + socket.address().port
socket.close()
await once(socket, 'close')
const url = 'http://' + bind
const service = spawn(bin, [], {
  env: { MONITOR_DB: ':memory:', MONITOR_BIND: bind, MONITOR_PASSWORD_HASH: hash, MONITOR_WRITE_TOKEN: token },
  stdio: 'inherit',
})
let browser
try {
  browser = await chromium.launch({executablePath:process.env.CHROME_BIN})
  const page = await browser.newPage({ viewport: { width: 1050, height: 900 } })
  const ingest = async (v) =>
    fetch(url + '/api/v1/snapshots', {
      method: 'POST',
      headers: { authorization: 'Bearer ' + token, 'content-type': 'application/json' },
      body: JSON.stringify(v),
    })
  assert.equal((await ingest({ ...snap, email: 'demo@example.invalid' })).status, 422)
  assert.equal((await ingest(snap)).status, 204)
  assert.equal((await ingest(snap)).status, 204)
  await page.goto(url)
  await page.getByLabel('只读口令').fill(password)
  await page.getByRole('button', { name: '登录' }).click()
  await page.getByText('运行概况').waitFor({ timeout: 5000 })
  const data = await (await page.goto(url + '/api/v1/feed')).json()
  await page.goto(url)
  assert.equal(data.snapshot.summary.eligible, 5)
  assert.equal(data.events.length, snap.alerts.length)
  assert.doesNotMatch(await page.locator('body').innerText(), /acct_|private|@example/)
  if (process.env.UI_SHOTS)
    await page.screenshot({ path: process.env.UI_SHOTS + '/muse-local.png', fullPage: true })
  await page.getByRole('link', { name: '告警' }).click()
  await page.getByText('告警与恢复').waitFor()
  await page.getByRole('link', { name: '日报' }).click()
  await page.getByText(/每日运维报告/).waitFor()
  await page.getByRole('button', { name: '退出' }).click()
  await page.getByLabel('只读口令').waitFor({timeout:5000})
  assert.equal((await page.request.get(url + '/api/v1/feed')).status(),401)
  console.log(
    'PASS quota-manager → local monitor → Chromium, login, private feed, redaction, events, reports and logout',
  )
} finally {
  service.kill()
  await browser?.close()
}
