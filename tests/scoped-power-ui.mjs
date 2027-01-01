// Use an isolated inventory. Never send power commands to a real guest.
import { chromium } from 'playwright-core'
import assert from 'node:assert/strict'
const browser = await chromium.launch({executablePath: process.env.CHROME})
const page = await browser.newPage({viewport: {width: 872, height: 960}})
page.setDefaultTimeout(7000)
const errors = [], writes = []
page.on('pageerror', e => errors.push(e.message))
await page.addInitScript(() => localStorage.setItem('hostable_token', 'test-only'))
const node = {node:'lab', status:'online', uptime:3000, maxcpu:2, maxmem:1024 ** 3, maxdisk:8 * 1024 ** 3}
const guests = [
  {...node, name:'workshop', vmid:201, type:'lxc', status:'stopped', canPower:true},
  {...node, name:'media', vmid:202, type:'qemu', status:'running', canPower:true, netin:3*1024**2, netout:512, diskread:2048},
  {...node, name:'router', vmid:203, type:'lxc', status:'running'},
  {...node, name:'base', vmid:204, type:'lxc', status:'stopped', template:true, canPower:true},
  ...Array.from({length:12}, (_,i) => ({...node, vmid:210+i, type:'lxc', name:i ? 'service-'+i : 'management-console', status:'running', canPower:true}))
]
const access = {readOnly:true, defaultNode:'lab'}
let offline = false, denied = false
await page.route('**/api/**', async route => {
  const req = route.request(), path = new URL(req.url()).pathname.slice(4)
  if (req.method() !== 'GET') {
    writes.push({method:req.method(), path, data:req.postDataJSON()})
    if (denied) return route.fulfill({status:403, json:{error:'Power access revoked'}})
    if (path === '/guests/210/power') return route.fulfill({status:202, json:{status:'submitted'}})
    if (path === '/guests/201/power') guests[0].status = 'running'
    if (path === '/guests/202/power') guests[1].status = 'stopped'
    return route.fulfill({json:{status:'ok'}})
  }
  if (offline && path === '/stats') return route.fulfill({status:502, json:{error:'offline'}})
  const data = {'/verify':access, '/stats':{...access,nodes:[node],guests},
    '/node/bridges':[], '/opnsense/dashboard':{configured:false}, '/secureweb/status':{configured:false},
    '/lxcs/201/snapshots':{data:[]}, '/lxcs/201/rrddata':{data:[]}, '/lxcs/203/rrddata':{data:[]}}
  return route.fulfill({json:data[path] || {}})
})
const button = name => page.getByRole('button', {name, exact:true})
const heading = name => page.getByRole('heading', {name, exact:true}).waitFor()
const link = name => page.getByRole('link', {name,exact:typeof name === 'string'})
const visibleDialog = page.getByRole('dialog')
const widthCheck = async () => assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth))
const shot = async name => {if (process.env.CAPTURE) await page.screenshot({path:process.env.CAPTURE+'/'+name+'.png'})}
const navigate = async (id, name) => {
  await page.evaluate(id => location.hash = '#lxc/'+id, id)
  await heading(name)
}
try {
  await page.goto('http://127.0.0.1:4173/#lxc')
  await heading('Guests')
  await link('Limited power').click()
  await heading('Guest power access')
  assert.equal(await page.locator('.scope a').count(), 14)
  await widthCheck()
  await shot('power-settings')
  await page.setViewportSize({width:375,height:812})
  await widthCheck()
  await page.locator('.scope').scrollIntoViewIfNeeded()
  await shot('power-settings-mobile')
  await page.setViewportSize({width:872,height:960})
  await link(/workshop.*201/).click()
  await heading('workshop')
  await button('Start').click()
  assert.match(await visibleDialog.innerText(),/Start workshop\?[\s\S]*LXC 201 · lab/)
  assert.equal(await button('Cancel').evaluate(el => el === document.activeElement),true)
  await page.keyboard.press('Escape')
  await visibleDialog.waitFor({state:'hidden'})
  await button('Snapshots').click()
  assert.equal(await button('Create snapshot').count(),0)
  assert.equal(await button('Console').count(),0)
  await button('Start').click()
  guests[0].node = 'other'
  await button('Confirm start').click()
  await page.getByText(/Power action canceled/).waitFor()
  assert.deepEqual(writes,[])
  guests[0].node = 'lab'
  offline = true
  await page.locator('.page-head').getByRole('button',{name:'Refresh',exact:true}).click()
  await page.getByText(/Changes are paused/).waitFor()
  assert.ok(await button('Start').isDisabled())
  offline = false
  await page.locator('.page-head').getByRole('button',{name:'Refresh',exact:true}).click()
  await button('Start').click()
  await button('Confirm start').click()
  await button('Shut down').waitFor()
  assert.deepEqual(writes, [{method:'POST',path:'/guests/201/power',
    data:{action:'start',name:'workshop',node:'lab',type:'lxc',confirmation:201}}])
  for (const action of ['Restart','Stop','Console']) assert.equal(await button(action).count(),0)
  await navigate(203, 'router')
  assert.equal(await button('Shut down').count(),0)
  await navigate(204, 'base')
  assert.equal(await button('Start').count(),0)
  await page.setViewportSize({width:375,height:812})
  await navigate(202, 'media')
  await page.getByText('3 MiB',{exact:true}).waitFor()
  await button('Shut down').click()
  assert.match(await visibleDialog.innerText(),/Shut down media\?[\s\S]*VM 202 · lab/)
  await widthCheck()
  await shot('power-mobile')
  assert.match(await visibleDialog.innerText(), /Hostable or LAN access.*Proxmox console/)
  const typed = page.getByLabel(/Type guest ID/)
  assert.ok(await button('Confirm shutdown').isDisabled())
  await typed.fill('203')
  assert.ok(await button('Confirm shutdown').isDisabled())
  await typed.fill('202')
  assert.ok(await button('Confirm shutdown').isEnabled())
  await button('Cancel').click()
  assert.equal(writes.length,1)
  denied = true
  await button('Shut down').click()
  assert.equal(await typed.inputValue(),'')
  await typed.fill('202')
  await button('Confirm shutdown').click()
  await page.getByText('Power access revoked').waitFor()
  await button('Shut down').waitFor()
  denied = false
  await button('Shut down').click()
  assert.equal(await typed.inputValue(),'')
  await typed.fill('202')
  await button('Confirm shutdown').click()
  await button('Start').waitFor()
  assert.equal(writes.length,3)
  for (const write of writes.slice(1)) assert.deepEqual(write, {method:'POST',path:'/guests/202/power',
    data:{action:'shutdown',name:'media',node:'lab',type:'qemu',confirmation:202}})
  await navigate(210,'management-console')
  await button('Shut down').click()
  await typed.fill('210')
  await button('Confirm shutdown').click()
  await page.getByText('Shutdown submitted. Check Proxmox for completion.').waitFor()
  assert.equal(writes.length,4)
  assert.equal(await page.getByText('management-console (210) shut down.',{exact:true}).count(),0)
  await link('All guests').click()
  await page.getByLabel('Guest type').selectOption('power')
  assert.equal(await page.locator('.list a').count(), 14)
  await widthCheck()
  assert.deepEqual(errors,[])
  console.log('PASS: limited power, typed shutdown ID, queued shutdown, changed identity, stale and denied access, graceful VM shutdown and mobile')
} catch (e) {
  console.error(errors,(await page.locator('body').innerText()).slice(-900))
  throw e
} finally {await browser.close()}
