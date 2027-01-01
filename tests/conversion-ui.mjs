// Run with playwright-core and CHROME against the local Vite server or frontend/dist.
// Hosted image names are inert fixture values. Only local UI assets reach the server.
import { chromium } from 'playwright-core'
import assert from 'node:assert/strict'

const base = 'http://127.0.0.1:4173/'
const pinned = 'registry-1.docker.io/library/nginx@sha256:' + 'a'.repeat(64)
const access = {readOnly:true, defaultNode:'fixture'}
const fixtures = {
  '/verify': {valid:true,...access},
  '/stats': {...access,nodes:[],guests:[]},
  '/nodes': {default_node:'fixture',data:[{node:'fixture'}]},
  '/node/bridges': ['vmbr2','vmbr0','vmbr1'],
  '/node/storages': {data:[
    {storage:'offline',active:0,content:'rootdir'},
    {storage:'bulk',active:1,content:'rootdir'},
    {storage:'fast',active:1,content:'rootdir'},
    {storage:'images',active:1,content:'vztmpl'}
  ]},
  '/databases': []
}
const browser = await chromium.launch({executablePath:process.env.CHROME})
const page = await browser.newPage({viewport:{width:1186,height:980}})
page.setDefaultTimeout(12000)
const previews = [], errors = [], requests = []
page.on('pageerror',e=>errors.push(e.message))
await page.addInitScript(()=>{
  localStorage.setItem('hostable_token','fixture')
  localStorage.setItem('hostable_rootfs_storage','fast')
  localStorage.setItem('hostable_bridge','vmbr1')
})
await page.route('**/*', async route=>{
  const req=route.request()
  const url=new URL(req.url())
  if(url.origin!==new URL(base).origin)return route.abort()
  if(!url.pathname.startsWith('/api/'))return route.continue()
  const path=url.pathname.slice(4)
  requests.push([req.method(),path])
  let json=fixtures[path]
  if(path==='/deploy/preview'){
    const body=req.postDataJSON()
    previews.push(body)
    json={
      node:body.node,image:{resolved_image:pinned,layers:3,user:'root'},
      storage:body.storage_pool,network:body.net_bridge,ip:body.ip_address,
      checks:['Node available','Image metadata compatible'],
      warnings:body.mountpoints.length?[]:['No persistent volume'],
      environment_keys:Object.keys(body.env_vars),
      checked_at:Math.floor(Date.now()/1000),expires_in_seconds:300
    }
  }
  if(!json)errors.push('Unexpected API request '+path)
  await route.fulfill({json:json||{},status:json?200:400})
})
const button = name=>page.getByRole('button',{name,exact:true})
const field = label=>page.getByLabel(label)
const see = text=>page.getByText(text,{exact:true}).waitFor()
const fits = async ()=>assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),'Page overflows the viewport')

try {
  await page.goto(base+'#converter')
  await field('OCI image').fill('docker pull nginx:1.28-alpine')
  assert.equal(await field('Application name').inputValue(),'nginx')
  await button('Quick preview').click()
  await see(pinned)
  await see('No persistent volume')
  assert.equal(previews.length,1)
  assert.equal(previews[0].image,'nginx:1.28-alpine')
  assert.equal(previews[0].storage_pool,'fast')
  assert.equal(previews[0].template_storage,'images')
  assert.equal(previews[0].net_bridge,'vmbr1')
  assert.equal(requests.some(([,path])=>path==='/databases'),false)
  assert.ok(await button('Deploy application').isDisabled())
  await fits()
  console.log('PASS: Docker pull normalization, hostname suggestion, saved placement defaults, pinned image preview and lazy database lookup')

  await button('Back').click()
  await button('Back').click()
  await page.getByRole('button',{name:/^Small/}).click()
  assert.equal(await field('CPU cores').inputValue(),'1')
  assert.equal(await field('Memory (MiB)').inputValue(),'512')
  assert.equal(await field('Root disk (GiB)').inputValue(),'4')
  await field('Root disk (GiB)').fill('7')
  assert.equal(await field('Root disk pool').getByText('offline').count(),0)
  await button('Continue').click()
  await field('Application readiness port').fill('80')
  await button('Add volume').click()
  await field('Mount path').fill('/data')
  await field('Size (GiB)').fill('21')
  await field('Storage pool').selectOption('bulk')
  await page.getByText('Environment variables',{exact:true}).click()
  await field('One KEY=value per line').fill('APP_KEY=fixture-secret')
  await see('28 GiB')
  await button('Check and review').click()
  await see('APP_KEY')
  assert.equal(previews.length,2)
  const plan=previews[1]
  assert.equal(plan.cores,1)
  assert.equal(plan.memory,512)
  assert.equal(plan.disk_size,'7G')
  assert.equal(plan.app_port,80)
  assert.deepEqual(plan.mountpoints,[{container:'/data',size_gb:21,storage:'bulk'}])
  assert.equal(plan.env_vars.APP_KEY,'fixture-secret')
  assert.ok(!(await page.locator('main').innerText()).includes('fixture-secret'))
  assert.ok(!(await page.evaluate(()=>JSON.stringify(localStorage))).includes('fixture-secret'))
  assert.ok(await button('Deploy application').isDisabled())
  await page.locator('main form').evaluate(form=>form.requestSubmit())
  await page.setViewportSize({width:375,height:780})
  await fits()
  await button('Back').click()
  await fits()
  await page.reload()
  await field('Mount path').waitFor()
  assert.equal(await field('Mount path').inputValue(),'/data')
  assert.equal(await field('One KEY=value per line').inputValue(),'')
  assert.deepEqual(requests.filter(([method])=>method!=='GET'),[['POST','/deploy/preview'],['POST','/deploy/preview']])
  assert.deepEqual(errors,[])
  console.log('PASS: resource presets, persistent storage, draft secret exclusion, mobile layout and blocked read-only submissions')
} catch(error) {
  console.error((await page.locator('body').innerText()).slice(-1800),errors)
  throw error
} finally {
  await browser.close()
}
