// No firewall or Proxmox connection. Only the local static site is served.
import {chromium} from 'playwright-core'
import assert from 'node:assert/strict'

const browser=await chromium.launch({executablePath:process.env.CHROME})
const page=await browser.newPage()
page.setDefaultTimeout(8000)
const errors=[]
page.on('pageerror',e=>errors.push(e.message))
const base='http://127.0.0.1:4173/'
const origin='https://firewall.test/'
const dashboard={configured:true,origin,name:'edge.test',version:'26.1',uptime:'5 days',at:Math.floor(Date.now()/1000),
  load:'0.42, 0.38, 0.32',used:536870912,total:1073741824,
  firmware:'update',missing:[],gateways:[
    {name:'WAN',address:'192.0.2.1',state:'Online',delay:'7 ms',loss:'0%'},
    {name:'Secondary',address:'192.0.2.2',state:'Offline',delay:'~',loss:'100%'}
  ]}
const details={version:'26.1',state:'update',reboot:true,target:'26.1.1',
  packages:[{name:'opnsense',old:'26.1',new:'26.1.1',reason:'upgrade'}]}
const firmware={configured:true,origin,allow_updates:true,phase:'idle',details,review:null}
const posts=[]
let mode='unconfigured'
await page.addInitScript(()=>localStorage.setItem('hostable_token','test-fixture'))
await page.route('**/api/**',async route=>{
  const req=route.request(),path=new URL(req.url()).pathname.slice(4)
  if(req.method()==='POST') posts.push([path,req.postDataJSON()])
  let json={}
  if(path==='/verify')json={valid:true}
  if(path==='/manager/updates')json={current_version:'fixture',policy:{automatic:true,check_interval_hours:6}}
  if(path==='/stats')json={cpu:1,ram:10,disk:2,activeLxcs:1}
  if(path==='/opnsense/dashboard'){
    if(mode==='denied')return route.fulfill({status:502,json:{error:'OPNsense denied access.'}})
    json=mode==='unconfigured'?{configured:false}:dashboard
  }
  if(path==='/opnsense/firmware')json=mode==='major'
    ? {...firmware,details:{...details,state:'upgrade'}}
    : mode==='disabled'?{...firmware,allow_updates:false}:firmware
  if(path==='/opnsense/firmware/check')json={...firmware,review:'test-review',checked_at:Math.floor(Date.now()/1000)}
  if(path==='/opnsense/firmware/install')json={...firmware,details:null,phase:'starting'}
  await route.fulfill({json})
})
const button=name=>page.getByRole('button',{name,exact:true})
const see=text=>page.getByText(text,{exact:false}).first().waitFor()
try{
  await page.goto(base+'#opnsense')
  await see('Connect a firewall')
  mode='connected'
  await button('Refresh').click()
  await see('1 of 2 online')
  await see('50%')
  await see('7 ms')
  await see('Offline')
  assert.equal(await page.getByRole('progressbar').getAttribute('value'),'50')
  await page.setViewportSize({width:375,height:820})
  assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=window.innerWidth),'Dashboard overflows a mobile screen')
  await page.setViewportSize({width:1280,height:850})
  mode='denied'
  await button('Refresh').click()
  await see('Showing the last successful reading')
  mode='connected'
  await button('Refresh').click()
  await page.getByText('OPNsense denied access.',{exact:false}).waitFor({state:'hidden'})
  await page.getByRole('link',{name:'Firmware updates →'}).click()
  await see('The firewall will reboot')
  await see('Portal updates')
  assert.equal(await button('Review installation').count(),0)
  assert.equal(posts.length,0)
  await button('Check OPNsense for updates').click()
  await page.locator('.firmware summary').click()
  await see('26.1.1')
  await button('Review installation').click()
  await button('Cancel').click()
  assert.equal(posts.length,1)
  await button('Review installation').click()
  const confirm=page.getByLabel('Type UPDATE',{exact:false})
  await confirm.fill('no')
  assert.ok(await button('Install firmware').isDisabled())
  await confirm.fill('UPDATE')
  await button('Install firmware').click()
  await see('Request sent')
  assert.deepEqual(posts,[['/opnsense/firmware/check',{}],
    ['/opnsense/firmware/install',{confirmation:'UPDATE',review:'test-review'}]])
  mode='major'
  await page.reload()
  await see('Complete this major upgrade')
  assert.equal(await button('Review installation').count(),0)
  mode='disabled'
  await page.reload()
  await see('Installation is disabled')
  assert.equal(await button('Review installation').count(),0)
  await page.getByRole('navigation',{name:'Main'}).getByRole('link',{name:'Overview',exact:true}).click()
  await see('1/2 gateways online')
  await page.getByRole('link',{name:'OPNsense ↗',exact:true}).click()
  await see('1 of 2 online')
  assert.equal(posts.length,2)
  assert.deepEqual(errors,[])
  console.log('PASS: dashboard, mobile width, errors, portal, cancellation, confirmation, major upgrade and disabled installs')
} catch(e) {
  console.error((await page.locator('body').innerText()).slice(-1500))
  console.error(errors)
  throw e
} finally {await browser.close()}
