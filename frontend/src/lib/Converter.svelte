<script lang="ts">
  import {onMount,onDestroy} from 'svelte';
  import {apiGet,apiPost,ApiError} from './api';
  import {infrastructure,watchJob,type Infrastructure,type TaskEvent} from './jobs';
  export let recipe:{image:string;hostname:string;port?:number;id?:string;version?:number;health?:any;volumes?:{container:string;size_gb:number}[]}|null=null;
  export let omada=false;
  const omadaPath='/var/lib/omada';
  let template='', templates:string[]=[], loadingTemplates=false, discovery=0;
  let dataSize=12, dataPool='';
  let image=recipe?.image||'',hostname=omada?'omada':recipe?.hostname||'',vmid=0,node='';
  let cpu=2,memory=omada?2048:1024,disk=omada?6:8,storage=localStorage.getItem('hostable_rootfs_storage')||'',templateStorage=localStorage.getItem('hostable_tpl_storage')||'';
  let bridge='',ip='dhcp',gateway='',port=omada?8043:recipe?.port||0,expose=false,domain='',env='',database='';
  let volumes=(recipe?.volumes||[]).map(v=>({...v,storage:''}));
  let apps:any[]=[],infra:Infrastructure={nodes:[],root:[],templates:[],bridges:[]};
  let step=0,error='',busy=false,review:any=null,reviewBody:any=null,acknowledged=false;
  let task='',status='',events:TaskEvent[]=[],cancel:(()=>void)|undefined;
  let attempt:{key:string;fingerprint:string;image?:string;task?:string}|null=null;
  const steps=['Application','Resources','Network and data','Review'];
  const draftKey=omada?'hostable_omada_draft':'hostable_deploy_draft';
  const attemptKey=omada?'hostable_omada_attempt':'hostable_deploy_attempt';
  function persist(){
    localStorage.setItem(draftKey,JSON.stringify({template,dataSize,dataPool,image,hostname,vmid,node,cpu,memory,disk,storage,templateStorage,bridge,ip,gateway,port,expose,domain,database,volumes,step,recipe:recipe?{id:recipe.id,version:recipe.version,image:recipe.image,hostname:recipe.hostname,port:recipe.port,health:recipe.health,volumes:recipe.volumes}:null}));
  }
  function changed(){review=null;reviewBody=null;acknowledged=false;persist();}
  async function discover(){
    const request=++discovery;
    loadingTemplates=omada;
    templates=[];
    try {
      const result=await infrastructure(node);
      if(request!==discovery)return;
      infra=result;
      node||=infra.defaultNode||infra.nodes[0]||'';
      storage=infra.root.includes(storage)?storage:infra.root[0]||'';
      templateStorage=infra.templates.includes(templateStorage)?templateStorage:infra.templates[0]||'';
      bridge=infra.bridges.includes(bridge)?bridge:infra.bridges[0]||'';
      if(omada){
        const rows=await apiGet('/node/templates?node='+encodeURIComponent(node));
        if(request!==discovery)return;
        templates=rows.map((r:any)=>r.volid).filter((v:unknown):v is string=>
          typeof v==='string' && /^[\w.-]+:vztmpl\/alpine-[\d.]+-omada_[\d.]+_amd64\.tar\.(xz|zst|gz)$/.test(v)
          && infra.templates.includes(v.split(':')[0]));
        if(!templates.includes(template))template=templates.length===1?templates[0]:'';
        if(!infra.root.includes(dataPool))dataPool='';
      }
      error='';
    } catch(e:any) {
      if(request===discovery)error=e.message;
    } finally {
      if(request===discovery)loadingTemplates=false;
    }
  }
  function follow(id:string){
    task=id;cancel?.();cancel=watchJob(id,(ev,s)=>{events=ev;status=s;if(['succeeded','failed','interrupted','cancelled'].includes(s))busy=false;});
  }
  onMount(async()=>{
    try{
      const d=JSON.parse(localStorage.getItem(draftKey)||'null');
      if(d&&!recipe){
        if(omada){
          template=d.template||'';
          dataSize=d.dataSize??12;
          dataPool=d.dataPool||'';
        }
        recipe=d.recipe||null;({image,hostname,vmid,node,cpu,memory,disk,storage,templateStorage,bridge,ip,gateway,port,expose,domain,database,volumes}=d);step=Math.min(d.step||0,2);}
      attempt=JSON.parse(sessionStorage.getItem(attemptKey)||'null');
      if(attempt?.image&&!attempt.task)image=attempt.image;
    }catch{localStorage.removeItem(draftKey);sessionStorage.removeItem(attemptKey);}
    await discover();
    if(!omada)try{const instances=await apiGet('/databases');apps=(await Promise.all(instances.filter((i:any)=>i.status==='ready').map((i:any)=>apiGet('/databases/'+i.id+'/apps')))).flat().filter((a:any)=>a.status==='ready');}catch{/* Database attachment is optional. */}
    if(attempt){
      try{
        if(!attempt.task){const saved=await apiGet('/deploy/requests/'+encodeURIComponent(attempt.key));attempt.task=saved.task_id;sessionStorage.setItem(attemptKey,JSON.stringify(attempt));}
        await apiGet('/jobs/'+encodeURIComponent(attempt.task!));follow(attempt.task!);
      }catch(e:any){
        if(attempt.task&&e instanceof ApiError&&e.status===404){task=attempt.task;status='history_expired';error='The earlier operation history expired. Inspect Applications and updates before starting another deployment.';}
        else error='The previous submission was not confirmed. Retry with the same configuration and secrets; its request key will prevent a duplicate.';
      }
    }
  });
  onDestroy(()=>cancel?.());
  function payload(){
    if(omada){
      if(loadingTemplates||!templates.includes(template))throw new Error('Choose an available Omada template in Resources.');
      if(!Number.isInteger(dataSize)||dataSize<1||dataSize>65536)throw new Error('Enter a whole number from 1 to 65536 GiB for Omada data.');
      const pool=dataPool||storage;
      if(!infra.root.includes(pool))throw new Error('Choose an available storage pool for Omada data.');
      return {
        hostname,vmid,node,cores:cpu,memory,disk_size:disk+'G',storage_pool:storage,
        image:'',ostemplate:template,template_storage:template.split(':')[0],
        net_bridge:bridge,ip_address:ip,gateway:gateway||null,app_port:8043,
        health:{port:8043},expose_secureweb:false,
        mountpoints:[{container:omadaPath,storage:pool,size_gb:dataSize}]
      };
    }
    const env_vars:Record<string,string>={};
    for(const line of env.split('\n').filter(l=>l.trim())){const i=line.indexOf('=');if(i<=0)throw new Error('Use KEY=value for each environment variable');env_vars[line.slice(0,i)]=line.slice(i+1);}
    return {image,hostname,vmid,node,cores:cpu,memory,disk_size:String(disk)+'G',template_storage:templateStorage,storage_pool:storage,net_bridge:bridge,ip_address:ip,gateway:gateway||null,app_port:port||null,expose_secureweb:expose,secureweb_domain:expose?domain:null,env_vars,mountpoints:volumes.map(v=>({...v,storage:v.storage||storage})),database_id:database||null,recipe:recipe?.id?{id:recipe.id,version:recipe.version}:null,health:recipe?.health||{port:port||null}};
  }
  async function next(){
    error='';
    if(omada&&step===1&&!templates.includes(template)){error="Choose an Omada template for this node.";return;}
    if(step<2){step++;persist();return;}
    busy=true;
    try{
      const body=payload();
      const result=await apiPost('/deploy/preview',body);
      if(stableString(body)!==stableString(payload()))throw new Error('Settings changed. Review the updated values.');
      review=result;
      reviewBody={...body,image:review.image.resolved_image||body.image,node:review.node};
      step=3;acknowledged=false;persist();
    }catch(e:any){error=e.message;}finally{busy=false;}
  }
  function stable(v:any):any{return Array.isArray(v)?v.map(stable):v&&typeof v==='object'?Object.fromEntries(Object.keys(v).sort().map(k=>[k,stable(v[k])])):v;}
  function stableString(body:unknown){return JSON.stringify(stable(body));}
  async function fingerprint(body:unknown){const digest=await crypto.subtle.digest('SHA-256',new TextEncoder().encode(JSON.stringify(stable(body))));return Array.from(new Uint8Array(digest),b=>b.toString(16).padStart(2,'0')).join('');}
  async function deploy(){
    if(!reviewBody||!review||Date.now()/1000>review.checked_at+review.expires_in_seconds){review=null;step=2;error='The review expired. Check the deployment again.';return;}
    busy=true;error='';
    try{
      const hash=await fingerprint(reviewBody);
      if(attempt&&attempt.fingerprint!==hash)throw new Error('An earlier submission is unresolved and used different parameters. Inspect Operation history before starting another deployment.');
      attempt||={key:crypto.randomUUID(),fingerprint:hash,image:reviewBody.image};
      sessionStorage.setItem(attemptKey,JSON.stringify(attempt));
      const result=await apiPost('/ansible/deploy',reviewBody,{'Idempotency-Key':attempt.key});
      attempt.task=result.task_id;sessionStorage.setItem(attemptKey,JSON.stringify(attempt));localStorage.removeItem(draftKey);
      follow(result.task_id);
    }catch(e:any){error=e.message;busy=false;if(e instanceof ApiError&&e.status===410&&e.data?.task_id){task=e.data.task_id;status='history_expired';}}
  }
  function startAnother(){attempt=null;sessionStorage.removeItem(attemptKey);task='';events=[];review=null;reviewBody=null;step=0;persist();}
</script>
<div class="platform">
  {#if omada}
    <h1>Deploy Omada Controller</h1>
    <p class="intro">Choose the uploaded Alpine template, then size the root disk and the persistent data volume separately.</p>
  {:else}
    <h1>Deploy an application</h1>
    <p class="intro">Choose an image, configure its infrastructure, and review live checks before deployment.</p>
  {/if}
  <ol class="wizard-steps" aria-label="Deployment steps">{#each steps as label,i}<li aria-current={i===step?'step':undefined} class:active={i===step}>{i+1}. {label}</li>{/each}</ol>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if task}
    <div class="panel"><h2>Deployment: {status}</h2><a href={'#jobs/'+encodeURIComponent(task)}>Open operation details</a><pre aria-live="polite">{events.map(e=>'['+e.step+'] '+e.message).join('\n')}</pre><p class="muted">Progress survives navigation and reconnects.</p>{#if ['succeeded','failed','interrupted','cancelled','history_expired'].includes(status)}<button class="secondary" on:click={startAnother}>Start another deployment</button>{/if}</div>
  {:else}
    <form on:submit|preventDefault={step===3?deploy:next} on:input={changed} on:change={changed}>
      {#if step===0}
        <div class="panel"><h2>Application</h2><div class="fields">{#if !omada}<label>OCI image<input required bind:value={image} placeholder="nginx:1.28-alpine"/></label>{/if}<label>Application name<input required bind:value={hostname} pattern="[a-zA-Z0-9][a-zA-Z0-9.-]*"/></label></div>{#if omada}<p class="muted">Upload the Alpine Omada archive to the node’s CT Templates storage first. The guest needs an amd64 CPU with AVX.</p>{:else}<p class="muted">Supported images use Linux amd64, gzip layers, a root image user and /bin/sh. Filesystem and boot checks finish during deployment.</p>{/if}</div>
      {:else if step===1}
        <div class="panel"><h2>Resources</h2><div class="fields">
          <label>Node<select required bind:value={node} on:change={discover}>{#each infra.nodes as n}<option>{n}</option>{/each}</select></label>
          <label>CPU cores<input required type="number" min="1" max="128" bind:value={cpu}/></label><label>Memory (MiB)<input required type="number" min="64" max="1048576" bind:value={memory}/></label>
          <label>Root disk (GiB)<input required type="number" min="1" max="65536" bind:value={disk}/></label><label>Root disk pool<select required bind:value={storage}>{#each infra.root as s}<option>{s}</option>{/each}</select></label>
          {#if omada}
            <label>Omada template
              <select required bind:value={template} disabled={loadingTemplates}>
                <option value="">{loadingTemplates?'Loading templates…':'Select a template'}</option>
                {#each templates as t}<option value={t}>{t}</option>{/each}
              </select>
            </label>
          {:else}
            <label>Template pool<select required bind:value={templateStorage}>{#each infra.templates as s}<option>{s}</option>{/each}</select></label>
          {/if}
        </div>{#if omada&&!loadingTemplates&&!templates.length}<p class="muted">No Omada archive found. Upload it to this node, then refresh infrastructure.</p>{/if}<details><summary>Advanced allocation</summary><label>VMID (0 allocates automatically)<input required type="number" min="0" max="999999999" bind:value={vmid}/></label></details><button type="button" class="secondary" on:click={discover}>Refresh infrastructure</button></div>
      {:else if step===2}
        <div class="panel"><h2>Network and readiness</h2><div class="fields"><label>Bridge<select required bind:value={bridge}>{#each infra.bridges as b}<option>{b}</option>{/each}</select></label><label>IP configuration<input required bind:value={ip} placeholder="dhcp or 192.168.1.20/24"/></label><label>Gateway for static IP<input bind:value={gateway}/></label>{#if !omada}<label>Application readiness port (0 disables)<input type="number" min="0" max="65535" bind:value={port}/></label><label>Public ingress<select bind:value={expose}><option value={false}>Disabled</option><option value={true}>Configured SecureWeb gateway</option></select></label>{#if expose}<label>Public domain<input required bind:value={domain}/></label>{/if}{/if}</div>{#if omada}<p class="muted">Hostable checks TCP port 8043 for the HTTPS dashboard. Public ingress is disabled.</p>{/if}</div>
        {#if omada}
          <div class="panel">
            <h2>Omada data</h2>
            <p class="muted">MongoDB, settings and certificates live on a separate volume at <code>{omadaPath}</code>.</p>
            <div class="fields">
              <label>Data volume size (GiB)
                <input type="number" required min="1" max="65536" step="1" bind:value={dataSize}/>
              </label>
              <label>Data storage pool
                <select bind:value={dataPool}>
                  <option value="">Same as root disk ({storage})</option>
                  {#each infra.root as pool}<option value={pool}>{pool}</option>{/each}
                </select>
              </label>
            </div>
            <p class="muted">The volume is included in Proxmox CT backups. Schedule backups separately. Deleting the guest can delete its data.</p>
          </div>
        {:else}
        <div class="panel"><h2>Persistent data</h2>{#each volumes as v,i}<div class="fields"><label>Mount path<input required bind:value={v.container} placeholder="/data"/></label><label>Size (GiB)<input required type="number" min="1" max="65536" bind:value={v.size_gb}/></label><label>Storage pool<select bind:value={v.storage}><option value="">Root disk pool</option>{#each infra.root as s}<option>{s}</option>{/each}</select></label><button type="button" class="danger" on:click={()=>{volumes=volumes.filter((_,j)=>i!==j);changed();}}>Remove volume</button></div>{/each}<button type="button" class="secondary" on:click={()=>{volumes=[...volumes,{container:'',size_gb:8,storage:''}];changed();}}>Add volume</button>
          <label>Hosted application database<select bind:value={database}><option value="">None</option>{#each apps as app}<option value={app.id}>{app.name} / {app.username}</option>{/each}</select></label>
        </div><div class="panel"><h2>Environment</h2><label>Environment variables, one KEY=value per line<textarea bind:value={env} spellcheck="false"></textarea></label><p class="muted">Draft infrastructure choices are saved in this browser. Secret values remain on this screen and must be entered again after reload.</p></div>
        {/if}
      {:else if review}
        <div class="panel"><h2>Review {hostname}</h2><dl><dt>{omada?'Template':'Image'}</dt><dd><code>{omada?reviewBody.ostemplate:review.image.resolved_image}</code></dd><dt>Resources</dt><dd>{cpu} cores · {memory} MiB RAM · {disk} GiB root disk</dd><dt>Infrastructure</dt><dd>{review.node} · {review.storage} · {review.network} · {review.ip}</dd>{#if omada}
          <dt>Omada data</dt>
          <dd>{reviewBody.mountpoints[0].size_gb} GiB on {reviewBody.mountpoints[0].storage} · <code>{omadaPath}</code></dd>
          <dt>Dashboard</dt><dd>HTTPS · 8043</dd>
          {:else}<dt>Persistent volumes</dt><dd>{volumes.length?volumes.map(v=>v.container+' ('+v.size_gb+' GiB)').join(', '):'None'}</dd><dt>Database</dt><dd>{review.database?.name||'None'}</dd><dt>Environment keys</dt><dd>{review.environment_keys.join(', ')||'None'}</dd>{/if}</dl><ul class="review-checks">{#each review.checks as check}<li>{omada&&check==='Image metadata compatible'?'Omada template selected from the node':check}</li>{/each}</ul>{#each review.warnings as warning}<p class="error">{warning}</p>{/each}<p class="muted">{omada?'The volume is allocated when this guest is created. Verify available storage before deployment.':'The image digest is fixed for deployment. Infrastructure is checked again when the job runs.'}</p>{#if review.warnings.length}<label class="review-ack"><input type="checkbox" bind:checked={acknowledged} on:input|stopPropagation on:change|stopPropagation/>I have reviewed these deployment warnings.</label>{/if}</div>
      {/if}
      {#if step>0}<button type="button" class="secondary" disabled={busy} on:click={()=>{step--;review=null;reviewBody=null;persist();}}>Back</button>{/if}
      <button disabled={busy||(omada&&step===1&&(loadingTemplates||!template))||(step===3&&(!review||(review.warnings.length&&!acknowledged)))}>{busy?'Checking…':step===3?'Deploy application':step===2?'Check and review':'Continue'}</button>
    </form>
  {/if}
</div>
<style>
  .review-checks{padding-left:1.3rem;margin:1rem 0}.review-ack{flex-direction:row;align-items:center;gap:.6rem}.review-ack input{width:1rem;height:1rem;padding:0;flex:none}
  .wizard-steps{display:flex;flex-wrap:wrap;gap:.75rem;list-style:none;padding:0}.wizard-steps li{padding:.6rem .9rem;border:1px solid #475569;border-radius:8px;color:#94a3b8}.wizard-steps .active{color:#fff;border-color:#38bdf8;background:#0c4a6e}dl{display:grid;grid-template-columns:140px 1fr;gap:.7rem}dt{color:#94a3b8}dd{margin:0;overflow-wrap:anywhere}a{color:#7dd3fc}@media(max-width:600px){dl{grid-template-columns:1fr}}
</style>
