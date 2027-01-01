// Playwright against a local dashboard. No live gateway or Proxmox requests.
import { chromium } from 'playwright-core'
import assert from 'node:assert/strict'

const browser = await chromium.launch({ executablePath: process.env.CHROME })
const page = await browser.newPage({viewport:{width:390, height:844}})
const errors = [], writes = []
page.setDefaultTimeout(8000)
page.on('pageerror', e => errors.push(e.message))

const base = 'http://127.0.0.1:4173/'
const first = {domain:'docs.example.test', target_ip:'192.0.2.8', target_port:8080,
  service_name:'Wiki', vmid:105, mode:'https', created_at:'2026-12-01T00:00:00Z'}
let routes = [first, {...first, domain:'git.example.test', target_ip:'2001:db8::10',
  service_name:'Forge', vmid:104}]
let mode = 'setup'

await page.addInitScript(() => localStorage.setItem('hostable_token', 'test-fixture'))
await page.route('**/api/**', async route => {
  const req = route.request()
  const path = new URL(req.url()).pathname.slice(4)
  let json = {}
  if (path === '/verify') json = {status:'ok', readOnly:true}
  if (path === '/stats') json = {readOnly:true, nodes:[], guests:[
    {vmid:105, type:'lxc', name:'wiki-guest', status:'running'},
    {vmid:104, type:'qemu', name:'git-guest', status:'stopped'}
  ]}
  if (path === '/secureweb/status') {
    if (mode === 'error') return route.fulfill({status:502,json:{error:'No gateway response'}})
    json = {configured:mode !== 'setup', connected:mode === 'live',
      gateway_url:mode === 'setup' ? '' : 'http://127.0.0.1:4181',
      routes_source:mode === 'setup' ? 'unavailable' : mode,
      routes:mode === 'setup' ? [] : routes,
      problem:mode === 'cached' ? 'Gateway authentication failed.' : null}
  }
  if (req.method() !== 'GET') {
    writes.push([req.method(), path, req.headers()['x-hostable-create-only']])
    if (path === '/secureweb/routes' && req.method() === 'POST') {
      const body = req.postDataJSON()
      if (body.domain === 'taken.example.test')
        return route.fulfill({status:409,json:{error:'This hostname is in use.'}})
      routes = [...routes.filter(item => item.domain !== body.domain), body]
    } else if (req.method() === 'DELETE') {
      routes = routes.filter(item => path !== '/secureweb/routes/' + item.domain)
    }
    json = {status:'ok'}
  }
  await route.fulfill({json})
})

const btn = name => page.getByRole('button',{name,exact:true})
const see = text => page.getByText(text).first().waitFor()
const panel = page.locator('.gateway')
const fit = async () => {
  const ok = await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth &&
    [...document.querySelectorAll('.gateway, .gateway .panel, .gateway dialog[open]')]
      .every(item => item.scrollWidth <= item.clientWidth + 1))
  assert.ok(ok,'SecureWeb overflows a narrow screen')
}
const refresh = () => panel.getByRole('button',{name:'Refresh',exact:true}).click()
try {
  await page.goto(base+'#secureweb')
  await see('Set up ingress')
  await fit()
  await btn('Diagnostics').click()
  await see('secureweb.py doctor')
  await fit()
  mode = 'live'
  await refresh()
  await see('[2001:db8::10]:8080')
  await fit()
  await panel.getByLabel('Filter by guest').selectOption('105')
  await see('1 of 2 routes')
  await panel.getByLabel('Search routes').fill('forge')
  await see('No matching routes')
  await btn('Clear filters').click()
  await panel.getByLabel('Sort routes').selectOption('service')
  assert.match(await panel.locator('li.route').first().innerText(), /git\.example\.test/)
  await btn('Duplicate docs.example.test').click()
  const hostname = panel.getByLabel('Public hostname')
  assert.equal(await hostname.inputValue(),'')
  assert.equal(await panel.getByLabel('Upstream IP address').inputValue(),first.target_ip)
  await fit()
  await hostname.fill('GIT.EXAMPLE.TEST')
  await btn('Register route').click()
  await see('already has a route')
  assert.equal(writes.length,0)
  await hostname.fill('taken.example.test')
  await btn('Register route').click()
  await see('This hostname is in use.')
  await hostname.fill('clone.example.test')
  await btn('Register route').click()
  await see('Registered clone.example.test.')
  await page.setViewportSize({width:1186,height:900})
  await btn('Edit clone.example.test').click()
  assert.ok(await hostname.evaluate(input => input.readOnly))
  await panel.getByLabel('HTTP port').fill('9090')
  await btn('Save changes').click()
  await see('192.0.2.8:9090')
  await btn('Remove clone.example.test').click()
  await btn('Cancel').click()
  assert.equal(writes.length,3)
  await btn('Remove clone.example.test').click()
  routes.find(item => item.domain === 'clone.example.test').target_port = 9091
  await btn('Remove route').click()
  await see('This route changed.')
  assert.equal(writes.length,3)
  await btn('Remove clone.example.test').click()
  await btn('Remove route').click()
  await see('Removed clone.example.test.')
  assert.deepEqual(writes,[
    ['POST','/secureweb/routes','true'], ['POST','/secureweb/routes','true'],
    ['POST','/secureweb/routes',undefined], ['DELETE','/secureweb/routes/clone.example.test',undefined]
  ])
  mode = 'cached'
  await refresh()
  await see('Gateway authentication failed.')
  assert.equal(await btn('Edit docs.example.test').count(),0)
  assert.equal(await btn('Add route').count(),0)
  mode = 'error'
  await refresh()
  await see('No gateway response')
  assert.equal(await btn('Add route').count(),0)
  mode = 'live'
  await refresh()
  await btn('Add route').waitFor()
  assert.deepEqual(errors,[])
  console.log('PASS: SecureWeb setup, mobile, filtering, duplicates, conflicts, edits, safe removal, outages and recovery')
} catch(error) {
  console.error((await panel.innerText({timeout:1000}).catch(() => '')).slice(-1500))
  console.error(errors)
  throw error
} finally {
  await browser.close()
}
