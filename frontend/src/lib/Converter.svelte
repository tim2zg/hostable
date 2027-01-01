<script lang="ts">
  import {onMount,onDestroy,tick} from 'svelte';
  import {readOnly} from './access';
  import Icon from './Icon.svelte';
  import {apiGet,apiPost,ApiError} from './api';
  import {infrastructure,watchJob,type Infrastructure,type TaskEvent} from './jobs';
  type Volume = {container:string;storage?:string;size_gb:number;ro?:boolean};
  type Recipe = {image:string;hostname:string;port?:number;id?:string;version?:number;health?:any;volumes?:Volume[];required_env?:string[]};
  export let recipe:Recipe|null=null;
  export let omada=false;
  const omadaPath='/var/lib/omada';
  let template='', templates:string[]=[], discovering=true, discovery=0;
  let dataSize=12, dataPool='';
  let image=recipe?.image||'',hostname=omada?'omada':recipe?.hostname||'',vmid=0,node='';
  let cpu=2,memory=omada?2048:1024,disk=omada?6:8,storage=localStorage.getItem('hostable_rootfs_storage')||'',templateStorage=localStorage.getItem('hostable_tpl_storage')||'';
  let bridge=localStorage.getItem('hostable_bridge')||'',ip='dhcp',gateway='',port=omada?8043:recipe?.port||0,expose=false,domain='',env='',database='';
  let volumes=(recipe?.volumes||[]).map(v=>({...v,storage:v.storage||''}));
  let apps:{id:string;name:string;username:string}[]=[],infra:Infrastructure={nodes:[],root:[],templates:[],bridges:[]};
  let dbLoading=false,dbLoaded=false,dbError='',disposed=false,restoring=true,restored=false;
  let step=0,error='',busy=false,review:any=null,reviewBody:any=null,acknowledged=false;
  let task='',status='',events:TaskEvent[]=[],cancel:(()=>void)|undefined;
  let attempt:{key:string;fingerprint:string;image?:string;task?:string}|null=null;
  let heading:HTMLHeadingElement;
  const steps=[omada?'Controller':'Image','Resources','Network & data','Review'];
  const presets=[
    {name:'Small',cpu:1,memory:512,disk:4},
    {name:'Standard',cpu:2,memory:1024,disk:8},
    {name:'Large',cpu:4,memory:4096,disk:16}
  ];
  $: dataSpace=omada?dataSize||0:volumes.reduce((sum,v)=>sum+(v.size_gb||0),0);
  $: totalSpace=(disk||0)+dataSpace;
  $: ready=!discovering&&infra.nodes.includes(node)&&infra.root.includes(storage)
    &&infra.bridges.includes(bridge)&&(omada?templates.includes(template):infra.templates.includes(templateStorage));
  $: if(step===2&&!omada&&!restoring&&!dbLoaded&&!dbLoading&&!dbError)void loadDatabases();
  function imageName(ref:string) {
    return ref.split('@')[0].split('/').pop()?.split(':')[0].toLowerCase()
      .replace(/[^a-z0-9-]+/g,'-').slice(0,63).replace(/^-+|-+$/g,'')||'';
  }
  function setImage(value:string) {
    const suggest=!hostname||hostname===imageName(image);
    image=value.replace(/^\s*docker\s+pull\s+(\S+)\s*$/,'$1');
    if(suggest)hostname=imageName(image);
  }
  function goTo(index:number) {
    step=index;
    error='';
    changed();
    void tick().then(()=>heading?.focus());
  }
  async function loadDatabases(){
    dbLoading=true;
    dbError='';
    try {
      const instances=await apiGet('/databases');
      const available=instances.filter((i:any)=>i.status==='ready');
      apps=(await Promise.all(available.map((i:any)=>apiGet('/databases/'+encodeURIComponent(i.id)+'/apps')))).flat().filter(a=>a.status==='ready');
      dbLoaded=true;
    } catch(e:any) {
      dbError=e.message||'Unable to list databases.';
    } finally {
      dbLoading=false;
    }
  }
  const draftKey=omada?'hostable_omada_draft':'hostable_deploy_draft';
  const attemptKey=omada?'hostable_omada_attempt':'hostable_deploy_attempt';
  function persist(){
    localStorage.setItem(draftKey,JSON.stringify({template,dataSize,dataPool,image,hostname,vmid,node,cpu,memory,disk,storage,templateStorage,bridge,ip,gateway,port,expose,domain,database,volumes,step,recipe:recipe?{id:recipe.id,version:recipe.version,image:recipe.image,hostname:recipe.hostname,port:recipe.port,health:recipe.health,volumes:recipe.volumes,required_env:recipe.required_env}:null}));
  }
  function changed(){review=null;reviewBody=null;acknowledged=false;persist();}
  async function discover(chosen=node){
    node=chosen;
    const request=++discovery;
    discovering=true;
    templates=[];
    try {
      const result=await infrastructure(node);
      if(request!==discovery)return;
      infra=result;
      if(!node)node=infra.defaultNode||infra.nodes[0]||'';
      if(!infra.nodes.includes(node))throw new Error('Choose an available node in Resources.');
      storage=infra.root.includes(storage)?storage:infra.root[0]||'';
      templateStorage=infra.templates.includes(templateStorage)?templateStorage:infra.templates[0]||'';
      bridge=infra.bridges.includes(bridge)?bridge:infra.bridges.includes('vmbr0')?'vmbr0':infra.bridges[0]||'';
      if(omada){
        const rows=await apiGet('/node/templates?node='+encodeURIComponent(node));
        if(request!==discovery)return;
        templates=rows.map((r:any)=>r.volid).filter((v:unknown):v is string=>
          typeof v==='string' && /^[\w.-]+:vztmpl\/alpine-[\d.]+-omada_[\d.]+_amd64\.tar\.(xz|zst|gz)$/.test(v)
          && infra.templates.includes(v.split(':')[0]));
        if(!templates.includes(template))template=templates.length===1?templates[0]:'';
        if(!infra.root.includes(dataPool))dataPool='';
      }
    } catch(e:any) {
      if(request===discovery){
        infra={...infra,root:[],templates:[],bridges:[]};
        error=e.message;
      }
    } finally {
      if(request===discovery)discovering=false;
    }
  }
  function follow(id:string){
    if(disposed)return;
    task=id;cancel?.();cancel=watchJob(id,(ev,s)=>{events=ev;status=s;if(['succeeded','failed','interrupted','cancelled'].includes(s))busy=false;});
  }
  onMount(async()=>{
    try{
      const d=JSON.parse(localStorage.getItem(draftKey)||'null');
      if(d&&!recipe){
        restored=true;
        if(omada){
          template=d.template||'';
          dataSize=d.dataSize??12;
          dataPool=d.dataPool||'';
        }
        recipe=d.recipe||null;({image,hostname,vmid,node,cpu,memory,disk,storage,templateStorage,bridge,ip,gateway,port,expose,domain,database,volumes}=d);step=Math.min(d.step||0,2);}
      attempt=JSON.parse(sessionStorage.getItem(attemptKey)||'null');
      if(attempt?.image&&!attempt.task)image=attempt.image;
    }catch{localStorage.removeItem(draftKey);sessionStorage.removeItem(attemptKey);}
    if(!attempt?.task)void discover();
    if(attempt){
      try{
        if(!attempt.task){const saved=await apiGet('/deploy/requests/'+encodeURIComponent(attempt.key));attempt.task=saved.task_id;sessionStorage.setItem(attemptKey,JSON.stringify(attempt));}
        await apiGet('/jobs/'+encodeURIComponent(attempt.task!));follow(attempt.task!);
      }catch(e:any){
        if(attempt.task&&e instanceof ApiError&&e.status===404){task=attempt.task;status='history_expired';error='The earlier operation history expired. Inspect Applications and updates before starting another deployment.';}
        else error='The previous submission was not confirmed. Retry with the same configuration and secrets to prevent a duplicate.';
      }
    }
    restoring=false;
  });
  onDestroy(()=>{disposed=true;discovery++;cancel?.();});
  function payload(){
    if(omada){
      if(discovering||!templates.includes(template))throw new Error('Choose an available Omada template in Resources.');
      if(!Number.isInteger(dataSize)||dataSize<1||dataSize>65536)throw new Error('Enter a whole number from 1 to 65536 GiB for Omada data.');
      const pool=dataPool||storage;
      if(!infra.root.includes(pool))throw new Error('Choose an available storage pool for Omada data.');
      return {
        hostname,vmid,node,cores:cpu,memory,disk_size:disk+'G',storage_pool:storage,
        image:'',ostemplate:template,template_storage:template.split(':')[0],
        net_bridge:bridge,ip_address:ip,gateway:ip==='dhcp'?null:gateway||null,app_port:8043,
        health:{port:8043},expose_secureweb:false,
        mountpoints:[{container:omadaPath,storage:pool,size_gb:dataSize}]
      };
    }
    const env_vars:Record<string,string>=Object.create(null);
    for(const line of env.split('\n').filter(l=>l.trim())){
      const i=line.indexOf('=');
      if(i<=0||!/^[a-zA-Z_][a-zA-Z0-9_]*$/.test(line.slice(0,i)))throw new Error('Use KEY=value for each environment variable.');
      const name=line.slice(0,i);
      if(name in env_vars)throw new Error('Duplicate environment key '+name+'.');
      env_vars[name]=line.slice(i+1);
    }
    return {
      image,hostname,vmid,node,cores:cpu,memory,disk_size:String(disk)+'G',template_storage:templateStorage,
      storage_pool:storage,net_bridge:bridge,ip_address:ip,gateway:ip==='dhcp'?null:gateway||null,app_port:port||null,
      expose_secureweb:expose,secureweb_domain:expose?domain:null,env_vars,
      mountpoints:volumes.map(v=>({...v,storage:v.storage||storage})),database_id:database||null,
      recipe:recipe?.id?{id:recipe.id,version:recipe.version}:null,health:{...recipe?.health,port:port||null}
    };
  }
  async function next(event:SubmitEvent){
    if(busy||restoring)return;
    error='';
    if(!omada&&step===0){
      image=image.trim();
      if(!image||/\s/.test(image)||image.includes('://')){error='Enter an image reference such as nginx:1.28-alpine.';return;}
    }
    if(step===1&&vmid>0&&vmid<100){error='Choose CT ID 100 or higher, or enter 0 to allocate automatically.';return;}
    if(omada&&step===1&&!templates.includes(template)){error="Choose an Omada template for this node.";return;}
    if(step<2&&event.submitter?.getAttribute('name')!=='preview'){goTo(step+1);return;}
    if(!ready){error='Check the selected node, storage and network bridge in Resources.';return;}
    busy=true;
    try{
      const body=payload();
      const result=await apiPost('/deploy/preview',body);
      if(disposed)return;
      if(stableString(body)!==stableString(payload()))throw new Error('Settings changed. Review the updated values.');
      if(!omada&&!result.image?.resolved_image)throw new Error('The registry did not return a pinned image. Retry the preview.');
      review=result;
      reviewBody={...body,image:review.image.resolved_image||body.image,node:review.node};
      step=3;acknowledged=false;persist();
      void tick().then(()=>heading?.focus());
    }catch(e:any){error=e.message;}finally{busy=false;}
  }
  function stable(v:any):any{return Array.isArray(v)?v.map(stable):v&&typeof v==='object'?Object.fromEntries(Object.keys(v).sort().map(k=>[k,stable(v[k])])):v;}
  function stableString(body:unknown){return JSON.stringify(stable(body));}
  async function fingerprint(body:unknown){const digest=await crypto.subtle.digest('SHA-256',new TextEncoder().encode(JSON.stringify(stable(body))));return Array.from(new Uint8Array(digest),b=>b.toString(16).padStart(2,'0')).join('');}
  async function deploy(){
    if($readOnly||busy||restoring||step!==3||task||(review?.warnings?.length&&!acknowledged))return;
    if(!reviewBody||!review||Date.now()/1000>review.checked_at+review.expires_in_seconds){goTo(2);error='The review expired. Check the deployment again.';return;}
    busy=true;error='';
    try{
      const hash=await fingerprint(reviewBody);
      if($readOnly||disposed){busy=false;return;}
      if(attempt&&attempt.fingerprint!==hash)throw new Error('An earlier submission is unresolved and used different parameters. Inspect Operation history before starting another deployment.');
      attempt||={key:crypto.randomUUID(),fingerprint:hash,image:reviewBody.image};
      sessionStorage.setItem(attemptKey,JSON.stringify(attempt));
      const result=await apiPost('/ansible/deploy',reviewBody,{'Idempotency-Key':attempt.key});
      attempt.task=result.task_id;sessionStorage.setItem(attemptKey,JSON.stringify(attempt));localStorage.removeItem(draftKey);
      env='';reviewBody=null;review=null;follow(result.task_id);
    }catch(e:any){error=e.message;busy=false;if(e instanceof ApiError&&e.status===410&&e.data?.task_id){task=e.data.task_id;status='history_expired';}}
  }
  function startAnother(){
    attempt=null;sessionStorage.removeItem(attemptKey);task='';events=[];status='';env='';vmid=0;
    goTo(0);
    void discover();
  }
  function resetDraft(){
    if(busy||attempt)return;
    localStorage.removeItem(draftKey);
    recipe=null;restored=false;image='';hostname=omada?'omada':'';
    cpu=2;memory=omada?2048:1024;disk=omada?6:8;vmid=0;
    storage=localStorage.getItem('hostable_rootfs_storage')||'';
    templateStorage=localStorage.getItem('hostable_tpl_storage')||'';
    bridge=localStorage.getItem('hostable_bridge')||'';
    template='';dataSize=12;dataPool='';volumes=[];
    ip='dhcp';gateway='';port=omada?8043:0;expose=false;domain='';database='';env='';
    step=0;error='';review=null;reviewBody=null;acknowledged=false;
    void discover('');
  }
</script>
<div class="convert">
  <header class="page-head">
    <div>
      <h1 tabindex="-1" bind:this={heading}>{omada?'Deploy Omada Controller':'Docker to LXC'}</h1>
      <p class="muted">{omada?'Create an Alpine guest with a separate data volume.':'Run a Docker image in an unprivileged Proxmox container without a Docker daemon.'}</p>
    </div>
    {#if !omada&&!task&&!recipe?.id}<a href="#catalog" class="recipes"><Icon name="box" size={16}/> Browse recipes</a>{/if}
  </header>

  {#if task}
    <section class="panel">
      <h2>Deployment: {status||'queued'}</h2>
      {#if error}<p class="error" role="alert">{error}</p>{/if}
      <p class="muted">You can leave this page and follow the job in operation history.</p>
      {#if events.length}<pre aria-live="polite">{events.map(e=>'['+e.step+'] '+e.message).join('\n')}</pre>{/if}
      <div class="actions">
        <a href={'#jobs/'+encodeURIComponent(task)}>Open operation details</a>
        {#if ['succeeded','failed','interrupted','cancelled','history_expired'].includes(status)}
          <button class="secondary" on:click={startAnother}>Start another deployment</button>
        {/if}
      </div>
    </section>
  {:else}
    <ol class="steps" aria-label="Deployment steps">
      {#each steps as label,i}
        <li aria-current={i===step?'step':undefined} class:active={i===step} class:done={i<step}>
          {#if i<step}
            <button type="button" disabled={busy} on:click={()=>goTo(i)}>
              <span><Icon name="check" size={14}/></span>{label}
            </button>
          {:else}
            <span>{i+1}</span>{label}
          {/if}
        </li>
      {/each}
    </ol>
    {#if restored&&!attempt}
      <div class="draft">
        <span>Draft restored.{omada?'':' Re-enter any environment secrets before review.'}</span>
        <button type="button" class="secondary" disabled={busy} on:click={resetDraft}>Start fresh</button>
      </div>
    {/if}
    <div class="workspace">
      <form on:submit|preventDefault={step===3?deploy:next} on:input={changed} on:change={changed}>
        <fieldset disabled={busy||restoring}>
          {#if step===0}
            <section class="panel">
              <h2>{omada?'Alpine template':'Source image'}</h2>
              {#if omada}
                <p class="muted">Upload the Alpine Omada archive to CT Templates on your node. The guest requires an amd64 CPU with AVX.</p>
              {:else}
                <label>OCI image
                  <input required value={image} on:input={e=>setImage(e.currentTarget.value)} placeholder="nginx:1.28-alpine" spellcheck="false" autocomplete="off" autocapitalize="none"/>
                </label>
                <p class="hint">Paste an image tag, digest or <code>docker pull</code> command.</p>
              {/if}
              <label>Application name
                <input required bind:value={hostname} placeholder={omada?'omada':'nginx'} maxlength="63" pattern="[a-zA-Z0-9](?:[a-zA-Z0-9.]|-)*" spellcheck="false" autocomplete="off"/>
              </label>
              {#if !omada}
                <p class="hint">Used as the container hostname.</p>
                {#if recipe?.id}<p>Recipe <strong>{recipe.id} · v{recipe.version}</strong></p>{/if}
                <div class="note">
                  <Icon name="convert" size={18}/>
                  <p>Use a Linux amd64 image with gzip layers, a root image user and <code>/bin/sh</code>. Preview checks the registry and node. The filesystem and boot checks run during deployment.</p>
                </div>
              {/if}
            </section>
          {:else if step===1}
            <section class="panel">
              <div class="section-title">
                <h2>Placement</h2>
                <button type="button" class="secondary" disabled={discovering} on:click={()=>{error='';void discover();}}>
                  <Icon name="refresh" size={14}/> Refresh infrastructure
                </button>
              </div>
              <div class="fields">
                <label>Node
                  <select required bind:value={node} on:change={e=>{error='';void discover(e.currentTarget.value);}}>
                    {#if !infra.nodes.includes(node)}<option value="">Select node</option>{/if}
                    {#each infra.nodes as n}<option value={n}>{n}</option>{/each}
                  </select>
                </label>
                <label>Root disk pool
                  <select required bind:value={storage} disabled={discovering}>
                    {#each infra.root as pool}<option>{pool}</option>{/each}
                  </select>
                </label>
                {#if omada}
                  <label class="wide">Omada template
                    <select required bind:value={template} disabled={discovering}>
                      <option value="">{discovering?'Loading templates…':'Select a template'}</option>
                      {#each templates as t}<option value={t}>{t}</option>{/each}
                    </select>
                  </label>
                {:else}
                  <label>Template pool
                    <select required bind:value={templateStorage} disabled={discovering}>
                      {#each infra.templates as pool}<option>{pool}</option>{/each}
                    </select>
                  </label>
                {/if}
                <label>CT ID
                  <input required type="number" min="0" max="999999999" bind:value={vmid}/>
                  <span class="hint">Use 0 for automatic allocation.</span>
                </label>
              </div>
              {#if !discovering}
                {#if omada&&!templates.length}<p class="warning">No Omada archive found. Upload it to this node, then refresh infrastructure.</p>{/if}
                {#if !infra.root.length||!infra.templates.length}<p class="warning">This node needs active storage for root disks and CT templates.</p>{/if}
                {#if !infra.bridges.length}<p class="warning">No network bridges are available on this node.</p>{/if}
              {/if}
            </section>
            <section class="panel">
              <h2>Resources</h2>
              {#if !omada}
                <div class="presets">
                  {#each presets as p}
                    <button type="button" class="secondary" aria-pressed={cpu===p.cpu&&memory===p.memory&&disk===p.disk}
                      on:click={()=>{cpu=p.cpu;memory=p.memory;disk=p.disk;changed();}}>
                      {p.name}<small>{p.cpu} CPU · {p.memory} MiB · {p.disk} GiB</small>
                    </button>
                  {/each}
                </div>
              {/if}
              <div class="fields thirds">
                <label>CPU cores<input required type="number" min="1" max="128" bind:value={cpu}/></label>
                <label>Memory (MiB)<input required type="number" min="64" max="1048576" bind:value={memory}/></label>
                <label>Root disk (GiB)<input required type="number" min="1" max="65536" bind:value={disk}/></label>
              </div>
              <p class="hint">Set persistent storage separately in the next step.</p>
            </section>
          {:else if step===2}
            <section class="panel">
              <h2>Network</h2>
              <div class="fields">
                <label>Bridge
                  <select required bind:value={bridge}>{#each infra.bridges as b}<option>{b}</option>{/each}</select>
                </label>
                <label>IP configuration<input required bind:value={ip} placeholder="dhcp or 192.168.1.20/24"/></label>
                {#if ip!=='dhcp'}<label>Gateway for static IP<input bind:value={gateway} placeholder="192.168.1.1"/></label>{/if}
                {#if !omada}
                  <label>Application readiness port
                    <input required type="number" min={recipe?.health?.port?1:0} max="65535" bind:value={port}/>
                    {#if !recipe?.health?.port}<span class="hint">Use 0 to check guest boot only.</span>{/if}
                  </label>
                  <label>Public ingress
                    <select bind:value={expose}><option value={false}>Disabled</option><option value={true}>SecureWeb gateway</option></select>
                  </label>
                  {#if expose}<label class="wide">Public domain<input required bind:value={domain} placeholder="app.example.com"/></label>{/if}
                {/if}
              </div>
              {#if omada}<p class="hint">The controller uses HTTPS on port 8043. Public ingress is disabled.</p>{/if}
            </section>
            {#if omada}
              <section class="panel">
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
                <p class="hint">Proxmox CT backups include this volume. Schedule backups separately. Deleting the guest can delete its data.</p>
              </section>
            {:else}
              <section class="panel">
                <div class="section-title">
                  <h2>Persistent data</h2>
                  <button type="button" class="secondary" on:click={()=>{volumes=[...volumes,{container:'',size_gb:8,storage:''}];changed();}}>
                    <Icon name="plus" size={14}/> Add volume
                  </button>
                </div>
                <p class="hint">Only data on mounted volumes carries over to a replacement container.</p>
                {#each volumes as v,i}
                  <div class="volume">
                    <div class="fields">
                      <label class="wide">Mount path<input required bind:value={v.container} placeholder="/data" maxlength="256"/></label>
                      <label>Size (GiB)<input required type="number" min="1" max="65536" bind:value={v.size_gb}/></label>
                      <label>Storage pool
                        <select bind:value={v.storage}><option value="">Root disk pool ({storage})</option>{#each infra.root as s}<option>{s}</option>{/each}</select>
                      </label>
                    </div>
                    <button type="button" class="secondary remove" on:click={()=>{volumes=volumes.filter((_,j)=>i!==j);changed();}}>
                      <Icon name="trash" size={14}/> Remove volume
                    </button>
                  </div>
                {/each}
                {#if dbError}
                  <p class="warning">{dbError}</p><button type="button" class="secondary" on:click={loadDatabases}>Retry databases</button>
                {/if}
                {#if apps.length||database||dbLoading}
                  <label>Hosted application database
                    <select bind:value={database} disabled={dbLoading}>
                      <option value="">{dbLoading?'Loading…':'None'}</option>
                      {#if database&&!apps.some(a=>a.id===database)}<option value={database}>{database} (saved)</option>{/if}
                      {#each apps as app}<option value={app.id}>{app.name} / {app.username}</option>{/each}
                    </select>
                  </label>
                {/if}
              </section>
              <details class="panel" open={!!recipe?.required_env?.length||!!env}>
                <summary>Environment variables</summary>
                {#if recipe?.required_env?.length}<p>This recipe requires <code>{recipe.required_env.join(', ')}</code>.</p>{/if}
                <label>One KEY=value per line<textarea rows="4" bind:value={env} spellcheck="false" autocomplete="off" placeholder="TZ=Europe/Zurich"></textarea></label>
                <p class="hint">Values stay out of saved drafts. Enter them again after reloading.</p>
              </details>
            {/if}
          {:else if review}
            <section class="panel">
              <h2>Review {hostname}</h2>
              <dl class="review">
                <dt>{omada?'Template':'Pinned image'}</dt>
                <dd><code>{omada?reviewBody.ostemplate:review.image.resolved_image}</code></dd>
                {#if !omada&&review.image.layers!=null}<dt>Image details</dt><dd>{review.image.layers} layers · user {review.image.user}</dd>{/if}
                <dt>Node</dt><dd>{review.node} · {vmid?'CT '+vmid:'Automatic CT ID'}</dd>
                <dt>Root disk</dt><dd>{disk} GiB on {review.storage}</dd>
                <dt>Network</dt><dd>{review.network} · {review.ip}{gateway&&ip!=='dhcp'?' via '+gateway:''}</dd>
                {#if omada}
                  <dt>Omada data</dt>
                  <dd>{reviewBody.mountpoints[0].size_gb} GiB on {reviewBody.mountpoints[0].storage} · <code>{omadaPath}</code></dd>
                  <dt>Dashboard</dt><dd>HTTPS · 8043</dd>
                {:else}
                  <dt>Readiness</dt><dd>{port?'Port '+port+(recipe?.health?.http_path||''):'Guest boot only'}</dd>
                  <dt>Public ingress</dt><dd>{expose?domain:'Disabled'}</dd>
                  <dt>Volumes</dt>
                  <dd>{#each reviewBody.mountpoints as v}<div><code>{v.container}</code> · {v.size_gb} GiB on {v.storage}{v.ro?' · read-only':''}</div>{:else}None{/each}</dd>
                  <dt>Database</dt><dd>{review.database?.name||'None'}</dd>
                  <dt>Environment keys</dt><dd>{review.environment_keys.join(', ')||'None'}</dd>
                {/if}
              </dl>
              <ul class="checks">
                {#each review.checks as check}
                  <li><Icon name="check" size={15}/>{omada&&check==='Image metadata compatible'?'Omada template selected from the node':check}</li>
                {/each}
              </ul>
              <p class="hint">Review valid until {new Date((review.checked_at+review.expires_in_seconds)*1000).toLocaleTimeString()}. Confirm available disk space before deploying.</p>
              {#each review.warnings as warning}<p class="warning">{warning}</p>{/each}
              {#if review.warnings.length&&!$readOnly}
                <label class="ack">
                  <input type="checkbox" bind:checked={acknowledged} on:input|stopPropagation on:change|stopPropagation/>
                  I have reviewed these deployment warnings.
                </label>
              {/if}
            </section>
          {/if}
          {#if error}<p class="error" role="alert">{error}</p>{/if}
          {#if step===2&&!discovering&&!ready}<p class="warning">Return to Resources to check the node, storage pools and bridge.</p>{/if}
          {#if step===3&&$readOnly}<p class="note"><Icon name="lock" size={16}/>This Proxmox connection is read-only. An account with deployment permissions is required to create the container.</p>{/if}
          <div class="actions">
            {#if step>0}<button type="button" class="secondary back" on:click={()=>goTo(step-1)}>Back</button>{/if}
            {#if step===0&&!omada&&!recipe?.required_env?.length}
              <button type="submit" name="preview" class="secondary" disabled={!ready||busy}>Quick preview</button>
            {/if}
            <button class="primary" type="submit" disabled={busy||(step===1&&!ready)||(step===2&&!ready)||(step===3&&($readOnly||!review||(review.warnings.length&&!acknowledged)))}>
              {busy?(step===3?'Submitting…':'Checking…'):step===3?'Deploy application':step===2?'Check and review':'Continue'}
            </button>
          </div>
        </fieldset>
      </form>
      <aside class="panel plan" aria-label="Container plan">
        <div class="section-title">
          <h2>Container plan</h2>
          <Icon name="box" size={18}/>
        </div>
        <strong class="name">{hostname||'New container'}</strong>
        <p class="source">{omada?'Alpine Linux · Omada':image||'Docker image'}</p>
        <dl>
          <dt><Icon name="server" size={15}/> Node</dt><dd>{node||(discovering?'Loading…':'—')}</dd>
          <dt><Icon name="cpu" size={15}/> CPU</dt><dd>{cpu||'—'} {cpu===1?'core':'cores'}</dd>
          <dt><Icon name="memory" size={15}/> Memory</dt><dd>{memory||'—'} MiB</dd>
          <dt><Icon name="network" size={15}/> Network</dt><dd>{bridge||'—'} · {ip==='dhcp'?'DHCP':ip}</dd>
          <dt><Icon name="disk" size={15}/> Disk total</dt><dd>{totalSpace} GiB</dd>
        </dl>
        <div class="track" aria-hidden="true"><i style:width={Math.min(100,Math.max(0,(disk||0)/Math.max(1,totalSpace)*100))+'%'}></i></div>
        <div class="legend">
          <span>Root · {disk||0} GiB</span><span>Data · {dataSpace} GiB</span>
        </div>
        <p class="foot">{#if $readOnly}<Icon name="lock" size={14}/>Read-only access allows previews only.{:else}<Icon name="shield" size={14}/>Nothing is created until you deploy.{/if}</p>
      </aside>
    </div>
  {/if}
</div>
<style>
  .convert { container-type:inline-size; min-width:0; }
  h1:focus { outline:none }
  .page-head { align-items:flex-start; flex-wrap:wrap; }
  .recipes,.note,.steps li,.steps button,.section-title,.draft,.actions,.foot,.checks li,.ack,dt,.legend,.legend span { display:flex; align-items:center; gap:8px; }
  .recipes { white-space:nowrap; margin-top:5px; }
  .steps { display:grid; grid-template-columns:repeat(4,minmax(0,1fr)); padding:0; margin:18px 0 20px; list-style:none; }
  .steps li { color:var(--muted); border-bottom:2px solid var(--line); padding:10px 0 12px; font-size:13px; font-weight:550; }
  .steps button { border:none; background:none; min-height:0; padding:0; color:inherit; font:inherit; }
  .steps span { display:grid; place-items:center; width:23px; height:23px; border:1px solid var(--line); border-radius:50%; font-size:12px; }
  .steps .active,.steps .done button:hover { color:var(--text); }
  .steps .active { border-color:var(--accent); }
  .active span { color:var(--bg); background:var(--accent); border-color:transparent; }
  .done span,.checks :global(svg),.plan .section-title :global(svg) { color:var(--accent); }
  .workspace { display:grid; grid-template-columns:minmax(0,1fr) minmax(255px,31%); gap:18px; align-items:start; }
  form,fieldset,.fields,label,.panel { min-width:0; }
  fieldset { border:none; margin:0; padding:0; }
  .panel { margin:0; padding:20px; overflow-wrap:anywhere; }
  .panel+.panel { margin-top:14px; }
  h2,summary { font-size:16px; font-weight:600; margin:0; letter-spacing:-.02em; }
  summary { cursor:pointer; }
  .section-title,.draft,.legend { justify-content:space-between; flex-wrap:wrap; }
  .section-title button,.draft button,.remove { font-size:12px; padding:6px 10px; min-height:30px; }
  .draft { color:var(--muted); margin-bottom:14px; font-size:13px; }
  .fields { display:grid; grid-template-columns:repeat(2,minmax(0,1fr)); gap:14px; margin-top:17px; }
  .thirds,.presets { grid-template-columns:repeat(3,minmax(0,1fr)); }
  .wide { grid-column:1 / -1; }
  label { display:flex; flex-direction:column; gap:7px; font-size:13px; font-weight:550; }
  .panel>label { margin-top:16px; }
  input,select,textarea { width:100%; min-width:0; font-size:14px; font-weight:400; }
  code,textarea,.source { font-family:ui-monospace,Consolas,monospace; font-size:12px; overflow-wrap:anywhere; }
  .muted,.hint,.source,.foot,.note,.draft { color:var(--muted); line-height:1.55; }
  .muted,.note,.warning,.error { font-size:13px; }
  .muted,.hint,.source { margin:6px 0 0; }
  .hint,.foot,.legend { font-size:12px; color:var(--muted); font-weight:400; }
  label .hint { margin-top:0; }
  .note,.foot,.volume,.checks { border-top:1px solid var(--line); margin:16px 0 0; padding:16px 0 0; align-items:flex-start; }
  .note p { margin:0; }
  .note :global(svg),.foot :global(svg) { flex:none; margin-top:2px; }
  .actions { justify-content:flex-end; flex-wrap:wrap; margin-top:16px; }
  .back { margin-right:auto; }
  .warning,.error { margin:14px 0 0; white-space:pre-wrap; overflow-wrap:anywhere; line-height:1.5; color:var(--warn); }
  .error,.remove { color:var(--danger); }
  .volume .fields { margin-top:0; }
  .remove { margin-top:10px; }
  .presets { display:grid; gap:7px; margin-top:14px; }
  .presets button { display:flex; flex-direction:column; align-items:flex-start; padding:9px; gap:4px; white-space:normal; text-align:left; }
  .presets button[aria-pressed=true] { color:var(--accent); border-color:var(--accent); }
  .presets small { color:var(--muted); font-size:11px; font-weight:400; }
  .plan { background:var(--panel); }
  .name { display:block; margin-top:21px; font-size:18px; font-weight:600; letter-spacing:-.025em; }
  .plan .source { margin-top:3px; }
  dl { display:grid; grid-template-columns:auto minmax(0,1fr); gap:13px; margin:20px 0 0; font-size:13px; }
  dt { color:var(--muted); align-self:start; }
  dd { margin:0; overflow-wrap:anywhere; font-variant-numeric:tabular-nums; }
  .plan dd { text-align:right; }
  .review { gap:11px 18px; }
  .track { display:flex; border-radius:3px; height:6px; margin:13px 0 8px; overflow:hidden; background:#86b1de; }
  .track i { background:var(--accent); }
  .legend span::before { content:''; width:7px; height:7px; background:var(--accent); border-radius:50%; }
  .legend span+span::before { background:#86b1de; }
  .checks { list-style:none; display:grid; gap:9px; font-size:13px; }
  .checks+.hint { margin-top:14px; }
  .ack { flex-direction:row; }
  .ack input { width:16px; height:16px; flex:none; accent-color:var(--accent); }
  pre { max-height:330px; overflow:auto; white-space:pre-wrap; overflow-wrap:anywhere; }
  @container (max-width:760px) {
    .workspace { grid-template-columns:minmax(0,1fr); }
  }
  @container (max-width:560px) {
    input,select,textarea { font-size:16px; }
    .panel { padding:15px; }
    .steps li,.steps button { flex-direction:column; gap:6px; text-align:center; font-size:12px; white-space:normal; }
    .steps li { padding-right:3px; }
    .presets { grid-template-columns:1fr; }
    .presets button { flex-direction:row; align-items:center; justify-content:space-between; gap:6px; }
    .fields { grid-template-columns:1fr; }
    .review { grid-template-columns:1fr; gap:3px; }
    .review dd { margin-bottom:8px; }
    .actions button { padding-inline:12px; }
  }
</style>
