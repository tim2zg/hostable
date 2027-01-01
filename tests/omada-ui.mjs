// No live manager or Proxmox connection. Every API request is intercepted.
import { chromium } from 'playwright-core'
import assert from 'node:assert/strict'

const browser = await chromium.launch({ executablePath: process.env.CHROME })
const page = await browser.newPage()
page.setDefaultTimeout(8000)
page.on('pageerror', e => console.error(e))
const base = 'http://127.0.0.1:4173/'
const volid = 'templates:vztmpl/alpine-3.23-omada_6.4.0.53_amd64.tar.xz'
let preview, submitted, key, available = false
const pool = storage => ({storage, active: 1, content:'rootdir'})
const fixtures = {
  '/verify': {valid:true,readOnly:false}, '/stats':{nodes:[],guests:[],readOnly:false}, '/recipes': [], '/databases': [],
  '/nodes': {default_node:'testnode',data:[{node:'testnode'}]},
  '/node/bridges': ['testbr0'],
  '/node/storages': {data:[pool('root'),pool('fast'),{storage:'templates',content:'vztmpl',active:1}]},
  '/jobs/task': {status:'succeeded',events:[]}
}
await page.addInitScript(() => localStorage.setItem('hostable_token','test-fixture'))
await page.routeWebSocket('**/api/ws/**', () => {})
await page.route('**/api/**', async route => {
  const req=route.request()
  const path=new URL(req.url()).pathname.slice(4)
  let value = fixtures[path]
  if(path==='/node/templates') {
    value = [{volid:'templates:vztmpl/debian-13-standard_amd64.tar.zst'}]
    if(available)value.push({volid})
  }
  if(path==='/deploy/preview'){
    preview=req.postDataJSON()
    value={node:preview.node, image:{template:preview.ostemplate}, storage:preview.storage_pool,
      network:preview.net_bridge,ip:preview.ip_address,environment_keys:[],checks:['Node available'],
      warnings:[],checked_at:Math.floor(Date.now()/1000),expires_in_seconds:300}
  }
  if(path==='/ansible/deploy'){
    submitted=req.postDataJSON()
    key=req.headers()['idempotency-key']
    value={task_id:'task'}
  }
  await route.fulfill({json:value??{}})
})
const button = name => page.getByRole('button',{name,exact:true}).click()
const size = page.getByLabel('Data volume size (GiB)')
const review = () => button('Check and review')
try {
  await page.goto(base+'#catalog')
  await button('Configure Omada')
  await button('Continue')
  await page.getByText(/No Omada archive/).waitFor()
  assert.equal(await page.getByRole('button',{name:'Continue'}).isDisabled(),true)
  available=true
  await button('Refresh infrastructure')
  await page.waitForFunction(() => document.querySelector('option[value*="alpine-"]'))
  await page.getByLabel('Root disk (GiB)').fill('9')
  await button('Continue')
  assert.equal(await size.inputValue(),'12')
  for (const invalid of ['','0','1.5','65537']){
    await size.fill(invalid)
    await review()
    assert.equal(preview,undefined)
  }
  await size.fill('24')
  await page.getByLabel('Data storage pool').selectOption('fast')
  await review()
  await page.getByText(/24 GiB on fast/).waitFor()
  await button('Back')
  await size.fill('32')
  await page.reload()
  await button('Configure Omada')
  await size.waitFor()
  assert.equal(await size.inputValue(),'32')
  await page.waitForFunction(() => Array.from(document.querySelectorAll('select')).some(s=>s.value==='fast'))
  await review()
  await page.getByText(/32 GiB on fast/).waitFor()
  assert.equal(preview.disk_size,'9G')
  assert.equal(preview.ostemplate,volid)
  assert.equal(preview.app_port,8043)
  assert.equal(preview.expose_secureweb,false)
  assert.deepEqual(preview.mountpoints,[{container:'/var/lib/omada',storage:'fast',size_gb:32}])
  await button('Deploy application')
  await page.getByText(/Deployment: succeeded/).waitFor()
  assert.deepEqual(submitted,preview)
  assert.ok(key)
  console.log('PASS: template filtering, required integer size, 12 to 24 to 32 GiB, separate 9 GiB root, saved draft, preview and submission')
  await page.goto(base+'#converter')
  await page.getByLabel('OCI image').waitFor()
  console.log('PASS: independent OCI wizard')
} catch (e) {
  console.log((await page.locator('body').innerText()).slice(-1600))
  throw e
} finally {
  await browser.close()
}
