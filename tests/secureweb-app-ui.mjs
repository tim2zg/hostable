import { chromium } from 'playwright-core'
import assert from 'node:assert/strict'

const browser = await chromium.launch({executablePath:process.env.CHROME})
const page = await browser.newPage({viewport:{width:390,height:844}})
page.setDefaultTimeout(10000)
await page.addInitScript(()=>localStorage.setItem('hostable_token','fixture'))
const errors=[], posts=[]
page.on('pageerror', e=>errors.push(e.message))
const app = {
  configured:true, can_install:true, version:'1.2.3', phase:'ready', origin:'https://example.invalid',
  source:{vmid:200,name:'manager',status:'stopped'},target:{vmid:201,name:'secureweb',status:'stopped'}
}
let configured=false, reject=false
await page.route('**/api/**', async route=>{
  const req=route.request(), path=new URL(req.url()).pathname.slice(4)
  if(req.method()==='POST'){
    posts.push([path,req.postDataJSON()])
    if(reject) return route.fulfill({status:409,body:'Source is running.'})
    return route.fulfill({status:202,json:{status:'submitted',vmid:201}})
  }
  const routes={
    '/verify':{valid:true}, '/recipes':[], '/monitoring':[], '/workloads':[], '/databases':[],
    '/secureweb/app':configured?app:{configured:false}
  }
  return route.fulfill({json:routes[path]||{}})
})

const card=page.getByRole('article',{name:'SecureWeb app'})
const refresh=card.getByRole('button',{name:'Refresh SecureWeb status'})
const install=card.getByRole('button',{name:'Install SecureWeb'})
try {
  await page.goto('http://127.0.0.1:4173/#catalog')
  await card.getByText('Setup required').waitFor()
  assert.equal(await install.count(),0)
  configured=true
  app.can_install=false
  await refresh.click()
  await card.getByText(/Read-only access/).waitFor()
  assert.equal(await install.count(),0)
  app.can_install=true
  await refresh.click()
  await card.getByText(/public routes/).waitFor()
  await install.waitFor()
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true)
  if(process.env.CAPTURE)await card.screenshot({path:process.env.CAPTURE+'/secureweb-app.png'})
  reject=true
  await install.click()
  await card.getByText('Source is running.').waitFor()
  assert.equal(await install.count(),0)
  reject=false
  await refresh.click()
  await install.evaluate(b=>{b.click();b.click()})
  await card.getByText('Start submitted').waitFor()
  assert.deepEqual(posts,Array(2).fill(['/secureweb/app/install',{vmid:201,source_vmid:200,version:'1.2.3'}]))
  assert.equal(await install.count(),0)
  app.phase='running'
  app.target.status='running'
  app.can_install=false
  await card.getByText('Running · unverified').waitFor()
  assert.equal(await card.getByText('Open gateway').count(),0)
  app.phase='verified'
  await card.getByText('Gateway verified').waitFor()
  assert.equal(await card.getByRole('link',{name:'Open gateway'}).getAttribute('href'),app.origin)
  app.phase='blocked'
  app.message='Keep the old gateway offline.'
  await page.goto('http://127.0.0.1:4173/#workloads/apps')
  await card.getByText(app.message).waitFor()
  assert.equal(await install.count(),0)
  assert.deepEqual(errors,[])
  console.log('SecureWeb missing, read-only, failed, submitted, verified and blocked states passed.')
} finally {
  await browser.close()
}
