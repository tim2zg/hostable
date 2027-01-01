// Exercises the network console in a local browser. All data is synthetic.
import { chromium } from 'playwright-core'
import assert from 'node:assert/strict'

const browser = await chromium.launch({executablePath:process.env.CHROME})
const page = await browser.newPage({viewport:{width:872,height:1000}})
page.setDefaultTimeout(8000)
const origin='http://127.0.0.1:4173/'
const failures=[],writes=[],read=[]
let denied=false
const fixtures={
  interfaces:[
    {name:'WAN',device:'igb0',mac:'02:00:00:00:00:00',status:'up',ipv4:'192.0.2.2/24',ipv6:'2001:db8:1000:b001:0001:0002:0003:0004/64',rx:1048576,tx:0},
    {name:'LAN',device:'igb1',status:'down',ipv4:'10.0.0.1/24',rx:null,tx:256}
  ],
  clients:Array.from({length:29},(_,i)=>({ip:'10.0.0.'+(i+2),mac:'02:11:22:33:44:55',hostname:'client-'+i+'.test',interface:i===0?'Guest':'LAN',vendor:'Example',expires:'500 s'})),
  rules:[
    {description:'Block guest access to private services',action:'block',interface:'Guest',direction:'in',protocol:'TCP',source:'GUEST_NET',destination:'INTERNAL_SERVICES',destination_port:'443',log:true,enabled:true},
    {description:'Allow DNS',action:'pass',interface:'LAN',protocol:'TCP/UDP',source:'! VISITORS',destination:'DNS',destination_port:'53',log:false,enabled:false}
  ],
  aliases:[{name:'INTERNAL_SERVICES',type:'network',description:'Internal network '+('A'.repeat(125)),enabled:true}],
  services:[{name:'Resolver',description:'Unbound DNS',id:'unbound',running:true,locked:false},{name:'NTP',description:'Clock sync',running:false,locked:null}]
}
page.on('pageerror',e=>failures.push(e.message))
await page.addInitScript(()=>localStorage.setItem('hostable_token','fixture'))
await page.route('**/api/**',async route=>{
  const req=route.request(), path=new URL(req.url()).pathname.slice(4)
  if(req.method()!=='GET') writes.push(path)
  const reply=json=>route.fulfill({json})
  const at=Math.trunc(Date.now()/1000)
  if(path==='/verify')return reply({readOnly:true,defaultNode:'lab'})
  if(path==='/opnsense/dashboard')return reply({configured:true,origin:'https://gateway.test/',name:'gateway.test',version:'26.1',at,gateways:[],missing:[]})
  if(path.startsWith('/opnsense/network/')){
    const view=path.split('/').at(-1)
    read.push(view)
    if(denied)return route.fulfill({status:502,body:'OPNsense denied access.'})
    const items=fixtures[view]
    return reply({at,items,total:view==='clients'?79:items.length,truncated:view==='clients'})
  }
  return reply({})
})
const see=text=>page.getByText(text,{exact:false}).first().waitFor()
const tab=name=>page.getByRole('navigation',{name:'Firewall views'}).getByRole('link',{name,exact:true}).click()
const button=name=>page.getByRole('button',{name,exact:true})
const fit=async()=>assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),'The page overflows')
const snap=async name=>{if(process.env.CAPTURE) await page.screenshot({path:process.env.CAPTURE+'/'+name+'.png'})}

try{
  await page.goto(origin+'#opnsense')
  await see('System health')
  assert.deepEqual(read,[])
  await tab('Interfaces')
  await see('1 MiB')
  await see('0 B')
  await button('Inspect WAN').click()
  await see('igb0')
  await button('Copy MAC address').waitFor()
  await fit()
  assert.deepEqual(read,['interfaces'])
  await snap('network-interfaces')
  await tab('Devices')
  await see('Showing the first 29 of 79')
  await button('Next').click()
  await see('client-28.test')
  await page.getByLabel('Filter by Interface').selectOption('Guest')
  await see('1–1 of 1 entry')
  await button('Clear').click()
  await page.getByRole('searchbox').fill('client-27 lan')
  await see('client-27.test')
  assert.equal(await page.getByText('client-28.test',{exact:true}).count(),0)
  assert.deepEqual(read,['interfaces','clients'])
  await tab('Rules')
  await see('Port 443')
  await see('Disabled')
  await button('Inspect Block guest access to private services').click()
  await see('Logging')
  await snap('network-rules')
  await page.setViewportSize({width:375,height:822})
  await fit()
  await snap('network-mobile')
  await tab('Aliases')
  await see('Internal network')
  await fit()
  denied=true
  await tab('Services')
  await see('Status → Services')
  await fit()
  denied=false
  await button('Refresh').click()
  await see('Unbound DNS')
  await page.locator('tbody').getByText('Stopped',{exact:true}).waitFor()
  await fit()
  denied=true
  await button('Refresh').click()
  await see('Showing the last successful reading')
  await see('Unbound DNS')
  denied=false
  await page.goBack()
  await see('Internal network')
  await page.reload()
  await see('Internal network')
  await tab('Overview')
  await see('System health')
  assert.deepEqual(read,['interfaces','clients','rules','aliases','services','services','services','aliases','aliases'])
  assert.deepEqual(failures,[])
  assert.deepEqual(writes,[])
  console.log('PASS: on-demand firewall views, device filters, pagination, permissions, history, mobile and read-only requests')
}finally{await browser.close()}
