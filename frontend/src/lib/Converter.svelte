<script lang="ts">
  import {onMount,onDestroy} from 'svelte';
  import {apiGet,apiPost,ApiError} from './api';
  import {infrastructure,watchJob,type Infrastructure,type TaskEvent} from './jobs';
  export let recipe:{image:string;hostname:string;port?:number;id?:string;version?:number;health?:any;volumes?:{container:string;size_gb:number}[]}|null=null;
  let image=recipe?.image||'',hostname=recipe?.hostname||'',vmid=0,node='';
  let cpu=2,memory=1024,disk=8,storage=localStorage.getItem('hostable_rootfs_storage')||'',templateStorage=localStorage.getItem('hostable_tpl_storage')||'';
  let bridge='',ip='dhcp',gateway='',port=recipe?.port||0,expose=false,domain='',env='',database='';
  let volumes=(recipe?.volumes||[]).map(v=>({...v,storage:''}));
  let apps:any[]=[],infra:Infrastructure={nodes:[],root:[],templates:[],bridges:[]};
  let step=0,error='',busy=false,review:any=null,reviewBody:any=null,acknowledged=false;
  let task='',status='',events:TaskEvent[]=[],cancel:(()=>void)|undefined;
  let attempt:{key:string;fingerprint:string;image?:string;task?:string}|null=null;
  const steps=['Application','Resources','Network and data','Review'];
  const draftKey='hostable_deploy_draft',attemptKey='hostable_deploy_attempt';
  function persist(){
    localStorage.setItem(draftKey,JSON.stringify({image,hostname,vmid,node,cpu,memory,disk,storage,templateStorage,bridge,ip,gateway,port,expose,domain,database,volumes,step,recipe:recipe?{id:recipe.id,version:recipe.version,image:recipe.image,hostname:recipe.hostname,port:recipe.port,health:recipe.health,volumes:recipe.volumes}:null}));
  }
  function changed(){review=null;reviewBody=null;acknowledged=false;persist();}
  async function discover(){
    try{infra=await infrastructure(node);node||=infra.defaultNode||infra.nodes[0]||'';storage=infra.root.includes(storage)?storage:infra.root[0]||'';templateStorage=infra.templates.includes(templateStorage)?templateStorage:infra.templates[0]||'';bridge=infra.bridges.includes(bridge)?bridge:infra.bridges[0]||'';error='';}
    catch(e:any){error=e.message;}
  }
  function follow(id:string){
    task=id;cancel?.();cancel=watchJob(id,(ev,s)=>{events=ev;status=s;if(['succeeded','failed','interrupted','cancelled'].includes(s))busy=false;});
  }
  onMount(async()=>{
    try{
      const d=JSON.parse(localStorage.getItem(draftKey)||'null');
      if(d&&!recipe){recipe=d.recipe||null;({image,hostname,vmid,node,cpu,memory,disk,storage,templateStorage,bridge,ip,gateway,port,expose,domain,database,volumes}=d);step=Math.min(d.step||0,2);}
      attempt=JSON.parse(sessionStorage.getItem(attemptKey)||'null');
      if(attempt?.image&&!attempt.task)image=attempt.image;
    }catch{localStorage.removeItem(draftKey);sessionStorage.removeItem(attemptKey);}
    await discover();
    try{const instances=await apiGet('/databases');apps=(await Promise.all(instances.filter((i:any)=>i.status==='ready').map((i:any)=>apiGet('/databases/'+i.id+'/apps')))).flat().filter((a:any)=>a.status==='ready');}catch{/* Database attachment is optional. */}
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
    const env_vars:Record<string,string>={};
    for(const line of env.split('\n').filter(l=>l.trim())){const i=line.indexOf('=');if(i<=0)throw new Error('Use KEY=value for each environment variable');env_vars[line.slice(0,i)]=line.slice(i+1);}
    return {image,hostname,vmid,node,cores:cpu,memory,disk_size:String(disk)+'G',template_storage:templateStorage,storage_pool:storage,net_bridge:bridge,ip_address:ip,gateway:gateway||null,app_port:port||null,expose_secureweb:expose,secureweb_domain:expose?domain:null,env_vars,mountpoints:volumes.map(v=>({...v,storage:v.storage||storage})),database_id:database||null,recipe:recipe?.id?{id:recipe.id,version:recipe.version}:null,health:recipe?.health||{port:port||null}};
  }
  async function next(){
    error='';
    if(step<2){step++;persist();return;}
    busy=true;
    try{
      const body=payload();review=await apiPost('/deploy/preview',body);
      reviewBody={...body,image:review.image.resolved_image||body.image,node:review.node};
      step=3;acknowledged=false;persist();
    }catch(e:any){error=e.message;}finally{busy=false;}
  }
  function stable(v:any):any{return Array.isArray(v)?v.map(stable):v&&typeof v==='object'?Object.fromEntries(Object.keys(v).sort().map(k=>[k,stable(v[k])])):v;}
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
  <h1>Deploy an application</h1>
  <p class="intro">Choose an image, configure its infrastructure, and review live checks before deployment.</p>
  <ol class="wizard-steps" aria-label="Deployment steps">{#each steps as label,i}<li aria-current={i===step?'step':undefined} class:active={i===step}>{i+1}. {label}</li>{/each}</ol>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if task}
    <div class="panel"><h2>Deployment: {status}</h2><a href={'#jobs/'+encodeURIComponent(task)}>Open operation details</a><pre aria-live="polite">{events.map(e=>'['+e.step+'] '+e.message).join('\n')}</pre><p class="muted">Progress survives navigation and reconnects.</p>{#if ['succeeded','failed','interrupted','cancelled','history_expired'].includes(status)}<button class="secondary" on:click={startAnother}>Start another deployment</button>{/if}</div>
  {:else}
    <form on:submit|preventDefault={step===3?deploy:next} on:input={changed} on:change={changed}>
      {#if step===0}
        <div class="panel"><h2>Application</h2><div class="fields"><label>OCI image<input required bind:value={image} placeholder="nginx:1.28-alpine"/></label><label>Application name<input required bind:value={hostname} pattern="[a-zA-Z0-9][a-zA-Z0-9.-]*"/></label></div><p class="muted">Supported images use Linux amd64, gzip layers, a root image user and /bin/sh. Filesystem and boot checks finish during deployment.</p></div>
      {:else if step===1}
        <div class="panel"><h2>Resources</h2><div class="fields">
          <label>Node<select required bind:value={node} on:change={discover}>{#each infra.nodes as n}<option>{n}</option>{/each}</select></label>
          <label>CPU cores<input required type="number" min="1" max="128" bind:value={cpu}/></label><label>Memory (MiB)<input required type="number" min="64" max="1048576" bind:value={memory}/></label>
          <label>Root disk (GiB)<input required type="number" min="1" max="65536" bind:value={disk}/></label><label>Root disk pool<select required bind:value={storage}>{#each infra.root as s}<option>{s}</option>{/each}</select></label><label>Template pool<select required bind:value={templateStorage}>{#each infra.templates as s}<option>{s}</option>{/each}</select></label>
        </div><details><summary>Advanced allocation</summary><label>VMID (0 allocates automatically)<input required type="number" min="0" max="999999999" bind:value={vmid}/></label></details><button type="button" class="secondary" on:click={discover}>Refresh infrastructure</button></div>
      {:else if step===2}
        <div class="panel"><h2>Network and readiness</h2><div class="fields"><label>Bridge<select required bind:value={bridge}>{#each infra.bridges as b}<option>{b}</option>{/each}</select></label><label>IP configuration<input required bind:value={ip} placeholder="dhcp or 192.168.1.20/24"/></label><label>Gateway for static IP<input bind:value={gateway}/></label><label>Application readiness port (0 disables)<input type="number" min="0" max="65535" bind:value={port}/></label><label>Public ingress<select bind:value={expose}><option value={false}>Disabled</option><option value={true}>Configured SecureWeb gateway</option></select></label>{#if expose}<label>Public domain<input required bind:value={domain}/></label>{/if}</div></div>
        <div class="panel"><h2>Persistent data</h2>{#each volumes as v,i}<div class="fields"><label>Mount path<input required bind:value={v.container} placeholder="/data"/></label><label>Size (GiB)<input required type="number" min="1" max="65536" bind:value={v.size_gb}/></label><label>Storage pool<select bind:value={v.storage}><option value="">Root disk pool</option>{#each infra.root as s}<option>{s}</option>{/each}</select></label><button type="button" class="danger" on:click={()=>{volumes=volumes.filter((_,j)=>i!==j);changed();}}>Remove volume</button></div>{/each}<button type="button" class="secondary" on:click={()=>{volumes=[...volumes,{container:'',size_gb:8,storage:''}];changed();}}>Add volume</button>
          <label>Hosted application database<select bind:value={database}><option value="">None</option>{#each apps as app}<option value={app.id}>{app.name} / {app.username}</option>{/each}</select></label>
        </div><div class="panel"><h2>Environment</h2><label>Environment variables, one KEY=value per line<textarea bind:value={env} spellcheck="false"></textarea></label><p class="muted">Draft infrastructure choices are saved in this browser. Secret values remain on this screen and must be entered again after reload.</p></div>
      {:else if review}
        <div class="panel"><h2>Review {hostname}</h2><dl><dt>Image</dt><dd><code>{review.image.resolved_image}</code></dd><dt>Resources</dt><dd>{cpu} cores · {memory} MiB RAM · {disk} GiB root disk</dd><dt>Infrastructure</dt><dd>{review.node} · {review.storage} · {review.network} · {review.ip}</dd><dt>Persistent volumes</dt><dd>{volumes.length?volumes.map(v=>v.container+' ('+v.size_gb+' GiB)').join(', '):'None'}</dd><dt>Database</dt><dd>{review.database?.name||'None'}</dd><dt>Environment keys</dt><dd>{review.environment_keys.join(', ')||'None'}</dd></dl><ul class="review-checks">{#each review.checks as check}<li>{check}</li>{/each}</ul>{#each review.warnings as warning}<p class="error">{warning}</p>{/each}<p class="muted">The image digest is fixed for deployment. Infrastructure is checked again when the job runs.</p>{#if review.warnings.length}<label class="review-ack"><input type="checkbox" bind:checked={acknowledged} on:input|stopPropagation on:change|stopPropagation/>I have reviewed these deployment warnings.</label>{/if}</div>
      {/if}
      {#if step>0}<button type="button" class="secondary" disabled={busy} on:click={()=>{step--;review=null;reviewBody=null;persist();}}>Back</button>{/if}
      <button disabled={busy||(step===3&&(!review||(review.warnings.length&&!acknowledged)))}>{busy?'Checking…':step===3?'Deploy application':step===2?'Check and review':'Continue'}</button>
    </form>
  {/if}
</div>
<style>
  .review-checks{padding-left:1.3rem;margin:1rem 0}.review-ack{flex-direction:row;align-items:center;gap:.6rem}.review-ack input{width:1rem;height:1rem;padding:0;flex:none}
  .wizard-steps{display:flex;flex-wrap:wrap;gap:.75rem;list-style:none;padding:0}.wizard-steps li{padding:.6rem .9rem;border:1px solid #475569;border-radius:8px;color:#94a3b8}.wizard-steps .active{color:#fff;border-color:#38bdf8;background:#0c4a6e}dl{display:grid;grid-template-columns:140px 1fr;gap:.7rem}dt{color:#94a3b8}dd{margin:0;overflow-wrap:anywhere}a{color:#7dd3fc}@media(max-width:600px){dl{grid-template-columns:1fr}}
</style>
