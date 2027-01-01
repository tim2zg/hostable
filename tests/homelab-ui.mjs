// Keep overview telemetry scoped to the selected node. All requests stay mocked.
import { chromium } from 'playwright-core'
import assert from 'node:assert/strict'
const browser=await chromium.launch({executablePath:process.env.CHROME})
const page=await browser.newPage({viewport:{width:872,height:1269}})
page.setDefaultTimeout(5500)
const errors=[],calls=[]
page.on('pageerror',e=>errors.push(e.message))
await page.addInitScript(()=>localStorage.setItem('hostable_token','mock-only'))
const GiB=2**30
const node={node:'edge',status:'online',cpu:0.153,maxcpu:8,mem:14*GiB,maxmem:16*GiB,disk:50*GiB,maxdisk:120*GiB,uptime:320011}
const guests=['media','dns','web','proxy','storage','lab','metrics','git','database'].map((name,i)=>({
  ...node,status:'running',name,type:i%2?'lxc':'qemu',vmid:110+i,mem:(i===2?1.01:.1*i)*GiB,maxmem:GiB,netin:(i+1)*GiB,netout:i*2048,diskread:90000-i,diskwrite:i*2222
}))
const time=Math.floor(Date.now()/1000)
const data=Array.from({length:60},(_,i)=>({time:time-(60-i)*60,netin:2048+i*1024+8192*Math.sin(i/3)**2,
  netout:(i+1)*1024,cpu:.125+.065*Math.sin(i/2)**2,loadavg:1.25+i/60,iowait:i/30000,
  rootused:50*GiB,roottotal:120*GiB,memavailable:2.4*GiB,memused:14*GiB,memtotal:16*GiB,
  swapused:500*2**20,swaptotal:4*GiB}))
const access={readOnly:true,defaultNode:'edge'}
const activity={pveVersion:'pve-manager/9.0.1/abc',updates:[{name:'pve-manager',current:'9.0.1',version:'9.1.0'}],
  data:Array.from({length:7},(_,i)=>({type:i?'vzdump':'vzstart',vmid:111,starttime:time-i*60,status:i===1?'ERROR':i?'OK':null}))}
const mocks={'/verify':access,'/stats':{...access,nodes:[node,{...node,node:'spare',status:'offline'}],guests,storage:[
  {node:'edge',name:'local',type:'dir',status:'available',used:100*GiB,total:128*GiB},
  {node:'edge',name:'archive',type:'nfs',status:'unknown',used:null,total:null},
  {node:'spare',name:'unmounted',type:'nfs',status:'unknown',used:null,total:null}]},
  '/node/rrddata':{data},'/node/activity':activity,'/secureweb/status':{configured:false},
  '/opnsense/dashboard':{configured:false},'/manager/updates':{current_version:'v1.5.0'},'/workloads':[]}
await page.route('**/api/**',route=>{
  const req=route.request(),path=new URL(req.url()).pathname.slice(4)
  calls.push([req.method(),path])
  return route.fulfill({json:mocks[path]??{}})
})
const see=t=>page.getByText(t,{exact:true}).first().waitFor()
const layout=async w=>{
  await page.setViewportSize({width:w,height:1040})
  await page.evaluate(()=>window.scrollTo(0,0))
  assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),'Overflow at '+w)
  if(process.env.CAPTURE)await page.screenshot({path:process.env.CAPTURE+'/homelab-'+w+'.png',fullPage:true})
}
try {
  await page.goto('http://127.0.0.1:4173/')
  await see('Out 60 KiB/s')
  await see('28 GiB free of 128 GiB')
  await see('archive')
  await see('Failed')
  await see('Running')
  await see('Memory at 101%')
  await see('Connect a gateway')
  await layout(872)
  await page.getByLabel('History metric').selectOption('Load')
  const slider=page.getByLabel('Inspect history')
  await slider.press('Home')
  assert.match(await slider.getAttribute('aria-valuetext'),/Load average 1\.25/)
  await page.getByText('PVE 9.0.1').click()
  await see('9.0.1 → 9.1.0')
  await page.getByRole('button',{name:'Show more'}).click()
  assert.equal(await page.locator('.task').count(),7)
  const rank=page.getByLabel('Rank guests by usage')
  await rank.selectOption('netin')
  const top=page.locator('#guests-by-usage a.row').first()
  assert.equal(await top.getAttribute('href'),'#lxc/118')
  await see('9 GiB')
  await rank.selectOption('diskread')
  assert.equal(await top.getAttribute('href'),'#lxc/110')
  await layout(375)
  await layout(320)
  await layout(1440)
  await page.getByRole('combobox',{name:'Node',exact:true}).selectOption('spare')
  await see('unmounted')
  assert.equal(await page.getByLabel('History metric').count(),0)
  assert.equal(await page.getByText('Recent Proxmox tasks').count(),0)
  assert.equal(await page.getByText('archive').count(),0)
  assert(!calls.some(([method,path])=>method!=='GET'||path.startsWith('/lxcs/')))
  assert.deepEqual(errors,[])
  console.log('PASS: dashboard history, task status, package list, guest counters, storage and node isolation')
} catch(e){
  console.error(errors,(await page.locator('body').innerText()).slice(0,1250))
  throw e
} finally {await browser.close()}
