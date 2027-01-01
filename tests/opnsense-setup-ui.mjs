// All network calls to Hostable are intercepted. Never connects to a firewall.
import assert from 'node:assert/strict'
import {chromium} from 'playwright-core'

const browser = await chromium.launch({executablePath:process.env.CHROME})
const page = await browser.newPage({viewport:{width:872, height:1269}})
page.setDefaultTimeout(8000)
const errors=[], requests=[], posts=[]
page.on('pageerror', e => errors.push(e.message))
page.on('request', r => requests.push(r.url()))
const key = 'fixture-key=='
const secret = 'fixture-secret=='
const url = 'https://firewall.example.test:8443'
const pem = '-----BEGIN CERTIFICATE-----\nYWJjZA==\n-----END CERTIFICATE-----'
const setup = '/opnsense/connection'
const snapshot = {configured:true,name:'edge.test',version:'26.1',origin:url+'/',at:1712345678,
  firmware:'none',gateways:[],missing:[],allow_updates:false}
const pinned = 'http://192.168.123.77'
const monitor = {...snapshot,origin:pinned+'/',http_origin:pinned,allow_http:true}
let mode = 'new'
await page.addInitScript(()=>localStorage.setItem('hostable_token','fixture'))
await page.route('**/api/**',async route => {
  const req=route.request(), path=new URL(req.url()).pathname.slice(4)
  if (req.method() === 'POST') posts.push({path,body:req.postDataJSON()})
  const json=body => route.fulfill({json:body})
  if (path==='/verify') return json({readOnly:true})
  if (path==='/opnsense/dashboard') {
    if (mode==='pinned') return json({configured:false,http_origin:pinned})
    if (mode==='monitor') return json(monitor)
    if (mode === 'broken') return route.fulfill({status:502,body:'OPNsense denied access.'})
    return json(mode==='saved'?snapshot:{configured:false})
  }
  if (path==='/opnsense/firmware' && mode==='monitor') return json({...monitor,phase:'idle'})
  if ((path===setup+'/test'||path===setup) && mode==='pinned') {
    if (path===setup) mode='monitor'
    return json(monitor)
  }
  if (path===setup+'/test') {
    if (mode==='denied') return route.fulfill({status:502,body:'OPNsense denied access.'})
    if (mode==='echo') return route.fulfill({status:502,body:'Bad credentials '+secret})
    return json({...snapshot,missing:['memory']})
  }
  if (path===setup) {
    mode='saved'
    return json({...snapshot,allow_updates:req.postDataJSON().allow_updates})
  }
  return json({})
})
const button = name=>page.getByRole('button',{name,exact:true})
const field = name=>page.getByLabel(name,{exact:true})
const see = text=>page.getByText(text,{exact:false}).first().waitFor()
const test = button('Test connection'), save = button('Save connection')
const address = field('Firewall URL')
const id = field('API key'), credential = field('API secret')
const sameWidth = async()=>assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),'Horizontal overflow')
const checkPrivacy = async()=>{
  const outputs = [requests.join(' '),await page.locator('body').innerText(),
    await page.evaluate(()=> JSON.stringify([localStorage,sessionStorage]))]
  for (const output of outputs) {
    for (const marker of [key,secret,pem]) assert.equal(output.includes(marker),false,'Unexpected credential exposure')
  }
}
const file = (name,body)=>({name,mimeType:'text/plain',buffer:Buffer.from(body)})
const shot = async name=>{if(process.env.CAPTURE) await page.screenshot({path:process.env.CAPTURE+'/'+name+'.png',fullPage:true})}
try {
  await page.goto('http://127.0.0.1:4173/#opnsense')
  await see('Connect a firewall')
  assert.equal(await button('Use '+pinned+' for monitoring only').count(),0)
  await sameWidth()
  await shot('setup-desktop')
  assert.equal(await save.isDisabled(),true)
  await address.fill('http://invalid.test/')
  await test.click()
  await see('Enter the firewall')
  assert.equal(posts.length,0)
  await address.fill(url+'/')
  assert.equal(await id.getAttribute('type'),'password')
  assert.equal(await credential.getAttribute('type'),'password')
  assert.equal(await field('Allow firmware installation').isChecked(),false)
  const pick = field('OPNsense key file')
  await pick.setInputFiles(file('repeated.txt','key=a\nkey=b\nsecret=c'))
  await see('Choose the OPNsense API download')
  assert.equal(await id.inputValue(),'')
  await pick.setInputFiles(file('apikey.txt','\ufeffkey='+key+'\r\nsecret='+secret+'\r\n'))
  await see('Key file imported')
  assert.equal(await id.inputValue(),key)
  assert.equal(await credential.inputValue(),secret)
  await page.locator('summary').filter({hasText:'Private CA certificate'}).click()
  await field('CA certificate file').setInputFiles(file('key.pem','-----BEGIN PRIVATE KEY-----\nprivate\n-----END PRIVATE KEY-----'))
  await see('Choose a single public CA')
  assert.equal(await field('Public CA certificate').inputValue(),'')
  await field('Public CA certificate').fill('not a certificate')
  await test.click()
  await see('Use one public CA')
  assert.equal(posts.length,0)
  await field('CA certificate file').setInputFiles(file('ca.pem',pem))
  await page.getByRole('button',{name:'Clear certificate'}).waitFor()
  assert.equal(await field('Public CA certificate').inputValue(),pem)
  await page.setViewportSize({width:375,height:800})
  await sameWidth()
  mode='denied'
  await test.click()
  await see('OPNsense denied access.')
  assert.equal(await save.isDisabled(),true)
  mode='echo'
  await test.click()
  await see('Unable to confirm the connection')
  await checkPrivacy()
  mode='new'
  await test.click()
  await see('Connection verified')
  await see('Unavailable — memory')
  assert.equal(await save.isEnabled(),true)
  await sameWidth()
  await shot('setup-mobile')
  await credential.fill('changed')
  assert.equal(await save.isDisabled(),true)
  await credential.fill(secret)
  await test.click()
  await see('Connection verified')
  assert.ok(posts.every(p=>p.path===setup+'/test'))
  await save.click()
  await see('Firewall connected.')
  await see('Monitoring only')
  assert.deepEqual(posts.at(-1),{path:setup,body:{url,key,secret,ca_pem:pem,allow_updates:false,replace:false}})
  await checkPrivacy()
  await button('Replace connection').click()
  assert.equal(await credential.inputValue(),'')
  assert.equal(await id.inputValue(),'')
  await button('Cancel').click()
  await see('Monitoring only')
  mode='broken'
  await page.reload()
  await see('OPNsense denied access.')
  await button('Replace connection').click()
  await address.fill(url)
  await id.fill(key)
  await credential.fill(secret)
  await test.click()
  await see('Connection verified')
  assert.equal(await save.isDisabled(),true)
  const confirm=field('Replace the saved connection with these settings')
  await confirm.check()
  assert.equal(await save.isEnabled(),true)
  await field('Allow firmware installation').check()
  assert.equal(await save.isDisabled(),true)
  await see('Each firmware installation requires separate confirmation')
  await test.click()
  await see('Connection verified')
  assert.equal(await confirm.isChecked(),false)
  await confirm.check()
  await save.click()
  await see('Manual updates enabled')
  assert.deepEqual(posts.at(-1),{path:setup,body:{url,key,secret,allow_updates:true,replace:true}})
  assert.equal(posts.filter(p=>p.path===setup).length,2)
  mode='pinned'
  await page.reload()
  await see('Connect a firewall')
  const useHttp = button('Use '+pinned+' for monitoring only')
  const accept = field('I accept the risk of unencrypted HTTP for this firewall')
  assert.equal(await address.inputValue(),'')
  await field('Allow firmware installation').check()
  await page.locator('summary').filter({hasText:'Private CA certificate'}).click()
  await field('Public CA certificate').fill(pem)
  await id.fill(key)
  await credential.fill(secret)
  const before=posts.length
  await address.fill(pinned+':8123')
  await test.click()
  await see('Enter the firewall')
  await useHttp.click()
  await see('Anyone who intercepts LAN traffic')
  assert.equal(await address.inputValue(),pinned)
  assert.equal(await field('Allow firmware installation').count(),0)
  assert.equal(await field('Public CA certificate').count(),0)
  assert.equal(await test.isDisabled(),true)
  assert.equal(await accept.isChecked(),false)
  assert.equal(posts.length,before)
  await sameWidth()
  await shot('setup-http')
  await accept.check()
  await button('Use HTTPS').click()
  assert.equal(await address.inputValue(),pinned.replace('http:', 'https:'))
  assert.equal(await field('Allow firmware installation').isChecked(),false)
  await useHttp.click()
  assert.equal(await accept.isChecked(),false)
  await accept.check()
  await test.click()
  await see('Connection verified')
  const expected={url:pinned,key,secret,allow_http:true,allow_updates:false,replace:false}
  assert.deepEqual(posts.at(-1),{path:setup+'/test',body:expected})
  await accept.uncheck()
  assert.equal(await save.isDisabled(),true)
  await accept.check()
  assert.equal(await save.isDisabled(),true)
  await test.click()
  await see('Connection verified')
  await save.click()
  await see('Firewall connected.')
  await see('Unencrypted HTTP')
  assert.deepEqual(posts.at(-1),{path:setup,body:expected})
  assert.equal(await page.locator('a[href="#workloads/opnsense"]').count(),0)
  await button('Replace connection').click()
  assert.equal(await accept.isChecked(),false)
  await button('Cancel').click()
  await page.goto('http://127.0.0.1:4173/#workloads/opnsense')
  await see('Firmware checks and installations require HTTPS')
  assert.equal(await button('Check OPNsense for updates').count(),0)
  assert.ok(posts.every(p=>p.path===setup || p.path===setup+'/test'))
  await checkPrivacy()
  await sameWidth()
  assert.deepEqual(errors,[])
  console.log('PASS: firewall setup, credential import, CA validation, test before save, mobile, explicit replacement and pinned HTTP monitoring')
} finally {await browser.close()}
