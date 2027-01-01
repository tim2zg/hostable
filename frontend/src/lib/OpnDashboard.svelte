<script lang="ts" module>
  export type View = 'interfaces' | 'clients' | 'rules' | 'aliases' | 'services';
  const permissions:Record<View | '',string> = {
    '':'Lobby → Dashboard and System → Gateways',
    interfaces:'Status → Interfaces',
    clients:'Diagnostics → ARP Table',
    rules:'Firewall → Rules',
    aliases:'Firewall → Aliases',
    services:'Status → Services'
  };
  const views: {id: View | '', label: string, icon: string}[] = [
    {id:'', label:'Overview', icon:'activity'},
    {id:'interfaces', label:'Interfaces', icon:'network'},
    {id:'clients', label:'Devices', icon:'monitor'},
    {id:'rules', label:'Rules', icon:'shield'},
    {id:'aliases', label:'Aliases', icon:'catalog'},
    {id:'services', label:'Services', icon:'server'}
  ];
  type Gateway={name:string,address:string,state:string,delay:string,loss:string};
  export type Snapshot={configured:boolean,allow_updates?:boolean,http_origin?:string|null,allow_http?:boolean,origin:string,name:string,version:string,at:number,
    firmware:string,uptime:string,load:string,used:string,total:string,gateways:Gateway[],missing:string[]};
</script>

<script lang="ts">
  import {onMount} from 'svelte';
  import {apiGet} from './api';
  import Icon from './Icon.svelte';
  export let compact=false;

  function activeView() {
    return views.find(item => location.hash === '#opnsense/' + item.id)?.id ?? '';
  }
  let view = activeView();
  function navigate() {
    if (compact || !location.hash.startsWith('#opnsense')) return;
    const next = activeView();
    if (view === next) return;
    view = next;
    saved = false;
    if (!view && data?.configured) void refresh();
  }
  let data:Snapshot|undefined;
  let editing=false;
  let submitting=false;
  let saved=false;
  function connected(result:Snapshot) {
    data=result;
    editing=false;
    error='';
    saved=true;
  }
  let busy=false, error='';
  const mb=(bytes:string)=>Math.round(Number(bytes)/1048576).toLocaleString();
  const metric=(value:string)=>value && value!=='~' ? value : '—';
  const healthy=(g:Gateway)=>['online','none'].includes(g.state?.toLowerCase());
  $: memory=data && Number(data.total)>0 && data.used!=null && isFinite(Number(data.used))
    ? Math.round(100*Number(data.used)/Number(data.total)) : null;
  $: online=(data?.gateways||[]).filter(healthy).length;
  $: unencrypted=data?.allow_http || data?.origin?.startsWith('http://');
  $: available=!unencrypted && ['update','upgrade'].includes(data?.firmware||'');
  const controller = new AbortController();
  async function refresh(){
    if(busy || editing || submitting)return;
    busy=true;
    saved=false;
    try{data=await apiGet('/opnsense/dashboard', controller.signal);error='';}
    catch(e:any){if (!controller.signal.aborted) error=e.message;}
    finally{busy=false;}
  }
  onMount(() => {
    function check() {
      if (!document.hidden && data?.configured !== false && (compact || !view || !data)) void refresh();
    }
    check();
    const timer = setInterval(check, compact ? 60000 : 30000);
    document.addEventListener('visibilitychange', check);
    return () => {
      clearInterval(timer);
      controller.abort();
      document.removeEventListener('visibilitychange', check);
    };
  });
</script>

<svelte:window on:hashchange={navigate}/>
{#if compact}
  {#if data?.configured || error}
    <div class="summary">
      <a href="#opnsense">OPNsense ↗</a>
      {#if error}<span class="warn">Telemetry unavailable</span>
      {:else if data}
        <span>{data.name||'Firewall'} · {data.version||'Version unavailable'}</span>
        {#if data.gateways.length}<span class:warn={online<data.gateways.length}>{online}/{data.gateways.length} gateways online</span>{/if}
        {#if unencrypted}<span class="warn">Unencrypted HTTP</span>
        {:else if available}<a href="#workloads/opnsense">Review firmware →</a>{/if}
      {/if}
    </div>
  {:else if data?.configured === false}
    <div class="summary">
      <span><Icon name="network" size={16}/> OPNsense · View gateways, devices and firewall rules</span>
      <a href="#opnsense">Connect firewall →</a>
    </div>
  {/if}
{:else}
  <section class="platform" aria-label="OPNsense dashboard">
    <header class="page-head">
      <div><h1>OPNsense</h1><p class="muted">{data?.configured ? data.name || data.origin : "Network health, devices and firewall policies"}</p></div>
      {#if !editing}
        <div class="actions">
          {#if !unencrypted}<a href="#workloads/opnsense">Firmware updates →</a>{/if}
          {#if data?.configured || (error && !data)}
            <button disabled={busy} on:click={()=>{ editing=true; saved=false; }}>
              <Icon name="settings" size={15}/>Replace connection
            </button>
          {/if}
          {#if !view || !data?.configured}
            <button class="secondary" disabled={busy || submitting} on:click={refresh}>
              <Icon name="refresh" size={15}/>{busy?'Refreshing…':'Refresh'}
            </button>
          {:else if !unencrypted}
            <a class="secondary" href={data.origin} target="_blank" rel="noreferrer">Open OPNsense <Icon name="external" size={14}/></a>
          {/if}
        </div>
      {/if}
    </header>
    {#if error && !editing}<p class="error" role="alert">{error} {data?.configured?'Showing the last successful reading.':''}</p>{/if}
    {#if editing || data?.configured===false}
      {#await import('./OpnConnection.svelte')}
        <p class="muted" role="status">Opening connection settings…</p>
      {:then form}
        <svelte:component this={form.default} replace={editing} origin={data?.origin || ''} httpOrigin={data?.http_origin || ''}
          bind:submitting onConnected={connected} onCancel={()=>editing=false}/>
      {:catch}
        <p class="error" role="alert">Could not load setup. Reload Hostable and try again.</p>
      {/await}
      <details class="panel permissions">
        <summary>Which OPNsense permissions do I need?</summary>
        <p>Start with dashboard access for a dedicated API user. Add only the views you need. Some permissions also grant write access in OPNsense.</p>
        <dl>
          {#each views as item}
            <div><dt><Icon name={item.icon} size={15}/>{item.label}</dt><dd>{permissions[item.id]}</dd></div>
          {/each}
          <div><dt><Icon name="updates" size={15}/>Firmware</dt><dd>System → Firmware</dd></div>
        </dl>
      </details>
    {:else if data?.configured}
      {#if saved}<p class="good" role="status"><Icon name="check" /> Firewall connected. Settings saved.</p>{/if}
      {#if unencrypted}<p class="warn">Unencrypted HTTP · Monitoring only. Replace the connection with HTTPS to enable firmware checks.</p>{/if}
      <nav aria-label="Firewall views">
        {#each views as item}
          <a href={item.id ? '#opnsense/' + item.id : '#opnsense'} aria-current={view === item.id ? 'page' : undefined}>
            <Icon name={item.icon} size={16}/>{item.label}
          </a>
        {/each}
      </nav>
      {#if view}
        {#await import('./OpnNetwork.svelte')}
          <p class="muted" role="status">Loading network view…</p>
        {:then network}
          {#key view}
            <svelte:component this={network.default} {view} permission={permissions[view]}/>
          {/key}
        {:catch}
          <p class="error" role="alert">Could not load network tools. Reload Hostable and try again.</p>
        {/await}
      {:else}
      <div class="panel">
        <header>
          <div><h2>System health</h2>
            <span class="muted">Updated {new Date(data.at*1000).toLocaleTimeString()} · Refreshes every 30 seconds</span>
          </div>
          <div class="actions">
            {#if data.allow_updates !== undefined}
              <span class="badge">{data.allow_updates ? 'Manual updates enabled' : 'Monitoring only'}</span>
            {/if}
            {#if !unencrypted}<a href={data.origin} target="_blank" rel="noreferrer">Open OPNsense ↗</a>{/if}
          </div>
        </header>
        {#if data.missing.length}<p class="warn">Unavailable — {data.missing.join(', ')}. Check the API account permissions.</p>{/if}
        <div class="metrics">
          <div>Firmware<strong>{data.version||'—'}</strong>
            {#if available}<a href="#workloads/opnsense">Update available</a>
            {:else if !unencrypted && data.firmware==='error'}<span class="warn">Check firmware</span>{/if}
          </div>
          <div>Uptime<strong>{data.uptime||'—'}</strong></div>
          <div>Load average<strong>{data.load||'—'}</strong>1, 5 and 15 minutes</div>
          <div>Memory<strong>{memory==null?'—':memory+'%'}</strong>
            {#if memory!=null}
              <progress aria-label="Memory used" value={memory} max="100"></progress>
              {mb(data.used)} of {mb(data.total)} MiB
            {/if}
          </div>
        </div>
      </div>
      <div class="panel">
        <header><h2>Gateways</h2>{#if data.gateways.length}<span class="badge">{online} of {data.gateways.length} online</span>{/if}</header>
        {#if data.gateways.length}
          <div class="scroll"><table>
            <thead><tr><th>Name</th><th>Address</th><th>State</th><th>Latency</th><th>Packet loss</th></tr></thead>
            <tbody>{#each data.gateways as g}
              <tr><td>{g.name||'—'}</td><td>{metric(g.address)}</td>
                <td><span class:good={healthy(g)} class:warn={!healthy(g)}>{healthy(g)?'Online':g.state||'Unknown'}</span></td>
                <td>{metric(g.delay)}</td><td>{metric(g.loss)}</td></tr>
            {/each}</tbody>
          </table></div>
        {:else}<p class="muted">No gateway readings available.</p>{/if}
      </div>
      {/if}
    {:else if !error}
      <p class="muted" role="status">Checking firewall connection…</p>
    {/if}
  </section>
{/if}

<style>
  header, .summary, .actions {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }
  .summary {
    padding: 13px 16px;
    border: 1px solid var(--line);
    background: var(--panel);
    border-radius: 10px;
    margin-bottom: 16px;
    color: var(--muted);
    font-size: 13px;
  }
  h2, .page-head p { overflow-wrap: anywhere }
  .page-head > div { min-width: 0 }
  nav { display: flex; gap: 4px; flex-wrap: wrap; padding-bottom: 10px; border-bottom: 1px solid var(--line); margin-bottom: 16px }
  nav a { display: inline-flex; align-items: center; gap: 7px; font-size: 13px; padding: 8px 12px; color: var(--muted); border-radius: 7px; font-weight: 550 }
  nav a:hover { background: var(--raised); color: var(--text); text-decoration: none }
  nav a[aria-current] { color: var(--accent); background: #1c342c }
  @media (max-width: 740px) {
    nav { display: grid; grid-template-columns: repeat(3, minmax(0,1fr)) }
    nav a { gap: 5px; justify-content: center; padding: 10px 1px; font-size: 12px }
    .actions { justify-content: flex-start }
  }
  @media (max-width: 359px) { nav a :global(svg) { display:none } }
  .permissions { max-width:860px; font-size:13px }
  .permissions summary { font-weight:550 }
  .permissions p,.permissions dd { color:var(--muted); margin-top:7px }
  .permissions dl { display:grid; grid-template-columns:repeat(auto-fit,minmax(min(220px,100%),1fr)); gap:16px; margin-top:16px }
  .permissions dt { display:flex; align-items:center; gap:7px; font-weight:550 }
  .permissions dt :global(svg) { color:var(--accent) }
  .metrics {
    display: grid;
    grid-template-columns: repeat(auto-fit,minmax(min(175px,100%),1fr));
    gap: 20px;
    padding-top: 18px;
    border-top: 1px solid var(--line);
    margin-top: 18px;
    color: var(--muted);
    font-size: 13px;
  }
  .metrics strong {
    display: block;
    color: var(--text);
    font-size: 19px;
    font-variant-numeric: tabular-nums;
    margin: 5px 0;
    overflow-wrap: anywhere;
  }
  progress { display: block; width: 100%; height: 6px; accent-color: var(--accent); margin-bottom: 6px; }
  .warn { color: var(--warn); }
  .good { color: var(--accent); }
  table { margin-top: 12px; white-space: nowrap; }
</style>
