// Exercise routing, resource data and read-only guest workflows with no live infrastructure.
import { chromium } from 'playwright-core'
import assert from 'node:assert/strict'
const browser = await chromium.launch({executablePath:process.env.CHROME})
const page = await browser.newPage({viewport:{width:1186,height:1160}})
page.setDefaultTimeout(10000)
const errors=[], writes=[]
page.on('pageerror', e=>errors.push(e.message))
await page.addInitScript(()=>localStorage.setItem('hostable_token','test-only'))
const GiB = 1024 ** 3
const access={readOnly:true, defaultNode:'lab'}
const node={node:'lab',status:'online',cpu:.086,maxcpu:12,mem:30*GiB,maxmem:32*GiB,disk:43*GiB,maxdisk:112*GiB,uptime:820059}
const guests=['influxdb','paperless','forge','controller','media','nas','web','grafana','lab-client','test'].map((name,i)=>({
  ...node,name,vmid:200+i,type:i===5 || i===8?'qemu':'lxc',status:i===9?'stopped':'running',
  cpu:(i*7%28+2)/100,mem:(i===3?.97:i*.08)*2*GiB,maxmem:2*GiB,maxcpu:2,disk:i===5?89*GiB:6*GiB,maxdisk:i===5?100*GiB:16*GiB
}))
const history = Array.from({length:60},(_,i)=>({time:Math.floor(Date.now()/1000)-(60-i)*60,
  cpu:.084+.01*Math.sin(i*2.5)+(i%13===0?.026:0),memused:(30+.07*Math.sin(i/6))*GiB,memtotal:32*GiB}))
let fail=false
const fixtures={
  '/verify':access, '/stats':{...access,nodes:[node],guests,activeVms:2,activeLxcs:7},
  '/manager/updates':{current_version:'1.5.0'},'/workloads':[],
  '/opnsense/dashboard':{configured:false},'/node/rrddata':{data:history},
  '/lxcs/203/rrddata':{data:history},'/lxcs/203/snapshots':{data:[]}
}
await page.route('**/api/**',async route=>{
  const req=route.request(), path=new URL(req.url()).pathname.slice(4)
  if(req.method()!=='GET') writes.push(path)
  if(fail && path==='/stats') return route.fulfill({status:502,json:{error:'offline'}})
  await route.fulfill({json:fixtures[path]??{}})
})
const see = s=>page.getByText(s,{exact:false}).first().waitFor()
const button = name=>page.getByRole('button',{name,exact:true})
const widthCheck=async()=>assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),'Horizontal overflow')
const shot=async name=>{if(process.env.CAPTURE) await page.screenshot({path:process.env.CAPTURE+'/'+name+'.png',fullPage:true})}
try {
  await page.goto('http://127.0.0.1:4173/')
  await see('Node overview')
  await see('Memory at 94%')
  const list = page.locator('#guests-by-usage')
  await list.getByText('controller',{exact:true}).waitFor()
  assert.equal(await list.locator('a.row').first().getAttribute('href'),'#lxc/203')
  await see('7/8')
  await see('2/2')
  await widthCheck()
  await shot('overview')
  await page.getByLabel('Rank guests by usage').selectOption('disk')
  assert.equal(await list.locator('a.row').first().getAttribute('href'),'#lxc/205')
  await list.locator('a.row').first().click()
  await page.getByRole('heading',{name:'nas',exact:true}).waitFor()
  assert.equal(await button('Stop').count(),0)
  await page.keyboard.press('Control+k')
  await page.getByLabel('Find a guest, ID or page').fill('203')
  await page.keyboard.press('Enter')
  await page.getByRole('heading',{name:'controller',exact:true}).waitFor()
  assert.equal(await button('Restart').count(),0)
  await widthCheck()
  await shot('detail')
  await button('Snapshots').click()
  await page.getByRole('link',{name:'All guests'}).click()
  await see('8 containers')
  await shot('guests')
  await page.setViewportSize({width:375,height:812})
  await widthCheck()
  await button('Open navigation').click()
  await page.getByRole('navigation').getByRole('link',{name:'Overview'}).click()
  await see('Node overview')
  await see('Memory at 94%')
  await widthCheck()
  await shot('mobile-overview')
  fail=true
  await button('Refresh overview').click()
  await see('Showing data from')
  fail=false
  await button('Retry').click()
  await page.getByText('Showing data from',{exact:false}).waitFor({state:'hidden'})
  assert.deepEqual(writes,[])
  assert.deepEqual(errors,[])
  console.log('PASS: overview, pressure, sorting, guest details, search, read-only, snapshots, mobile and stale data')
} catch (e) {
  console.error(errors,(await page.locator('body').innerText()).slice(-1000))
  throw e
} finally {await browser.close()}
