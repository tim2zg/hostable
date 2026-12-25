import { chromium } from 'playwright-core'
import assert from 'node:assert/strict'
const browser=await chromium.launch({executablePath:process.env.CHROME})
const page=await browser.newPage()
page.setDefaultTimeout(9000)
await page.addInitScript(()=>localStorage.setItem('hostable_token','fixture'))
let posts=[],updated=false,pools=['backup-a'],target=null
const errors=[]
page.on('pageerror',e=>errors.push(e.message))
await page.route('**/api/**',async r=>{
  const req=r.request(),path=new URL(req.url()).pathname.slice(4)
  const api={
    '/verify':{valid:true},'/databases':[], '/monitoring':[],
    '/workloads':[{id:'200',name:'controller',omada:true,node:'test',status:'ready',active:{vmid:200}},{id:'201',name:'ordinary',node:'test',status:'ready',active:{vmid:201,image:'test'}}],
    '/workloads/200/omada':{current:updated?'6.4.0.54':'6.4.0.53',target:updated?null:target,newest:target||'6.4.0.53',pools,preferred:null},
    '/jobs/demo':{id:'demo',status:'succeeded',events:[{step:'COMPLETE',sequence:1,message:'healthy'}]}
  }
  let json=api[path]||{}
  if(req.method()==='POST'){
    posts.push([path,req.postDataJSON()])
    updated=true
    json={task_id:'demo'}
  }
  await r.fulfill({json})
})
try {
  await page.goto('http://127.0.0.1:4173/#workloads')
  const update=page.getByRole('button',{name:'Update Omada',exact:true})
  await page.getByText('6.4.0.53 · Up to date').waitFor()
  assert.equal(await update.count(),0)
  assert.equal(await page.getByRole('button',{name:'Manage updates'}).count(),1)
  pools=[]
  target='6.4.0.54'
  await page.reload()
  await page.getByText('Enable a Proxmox backup',{exact:false}).waitFor()
  assert.ok(await update.isDisabled())
  pools=['backup-a','backup-b']
  await page.reload()
  await update.waitFor()
  assert.ok(await update.isDisabled())
  pools=['backup-a']
  await page.reload()
  await update.waitFor()
  assert.ok(await update.isEnabled())
  assert.equal(posts.length,0)
  await update.click()
  await page.getByText('6.4.0.54 · Up to date').waitFor()
  assert.deepEqual(posts,[['/workloads/200/omada',{version:'6.4.0.54',backup_storage:'backup-a'}]])
  assert.deepEqual(errors,[])
  console.log('PASS: single-click update, one POST, backup selection, real version refresh, unrelated applications unchanged')
} catch(e){
  console.error((await page.locator('body').innerText()).slice(-1100))
  throw e
} finally {await browser.close()}
