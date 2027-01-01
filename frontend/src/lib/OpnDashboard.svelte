<script lang="ts" module>
  type Gateway={name:string,address:string,state:string,delay:string,loss:string};
  export type Snapshot={configured:boolean,allow_updates?:boolean,origin:string,name:string,version:string,at:number,
    firmware:string,uptime:string,load:string,used:string,total:string,gateways:Gateway[],missing:string[]};
</script>

<script lang="ts">
  import {onMount} from 'svelte';
  import {apiGet} from './api';
  import Icon from './Icon.svelte';
  export let compact=false;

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
  $: available=['update','upgrade'].includes(data?.firmware||'');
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
      if (!document.hidden && data?.configured !== false) void refresh();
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

{#if compact}
  {#if data?.configured || error}
    <div class="summary">
      <a href="#opnsense">OPNsense ↗</a>
      {#if error}<span class="warn">Telemetry unavailable</span>
      {:else if data}
        <span>{data.name||'Firewall'} · {data.version||'Version unavailable'}</span>
        {#if data.gateways.length}<span class:warn={online<data.gateways.length}>{online}/{data.gateways.length} gateways online</span>{/if}
        {#if available}<a href="#workloads/opnsense">Review firmware →</a>{/if}
      {/if}
    </div>
  {/if}
{:else}
  <section class="platform" aria-label="OPNsense dashboard">
    <header class="page-head">
      <div><h1>OPNsense</h1><p class="muted">Firewall and gateway health</p></div>
      {#if !editing}
        <div class="actions">
          <a href="#workloads/opnsense">Firmware updates →</a>
          {#if data?.configured || (error && !data)}
            <button disabled={busy} on:click={()=>{ editing=true; saved=false; }}>
              <Icon name="settings" size={15}/>Replace connection
            </button>
          {/if}
          <button class="secondary" disabled={busy || submitting} on:click={refresh}>
            <Icon name="refresh" size={15}/>{busy?'Refreshing…':'Refresh'}
          </button>
        </div>
      {/if}
    </header>
    {#if error && !editing}<p class="error" role="alert">{error} {data?.configured?'Showing the last successful reading.':''}</p>{/if}
    {#if editing || data?.configured===false}
      {#await import('./OpnConnection.svelte')}
        <p class="muted" role="status">Opening connection settings…</p>
      {:then form}
        <svelte:component this={form.default} replace={editing} origin={data?.origin || ''}
          bind:submitting onConnected={connected} onCancel={()=>editing=false}/>
      {:catch}
        <p class="error" role="alert">Could not load setup. Reload Hostable and try again.</p>
      {/await}
    {:else if data?.configured}
      {#if saved}<p class="good" role="status"><Icon name="check" /> Firewall connected. Settings saved.</p>{/if}
      <div class="panel">
        <header>
          <div><h2>{data.name||'Firewall'}</h2>
            <span class="muted">Updated {new Date(data.at*1000).toLocaleTimeString()} · Refreshes every 30 seconds</span>
          </div>
          <div class="actions">
            {#if data.allow_updates !== undefined}
              <span class="badge">{data.allow_updates ? 'Manual updates enabled' : 'Monitoring only'}</span>
            {/if}
            <a href={data.origin} target="_blank" rel="noreferrer">Open OPNsense ↗</a>
          </div>
        </header>
        {#if data.missing.length}<p class="warn">Unavailable — {data.missing.join(', ')}. Check the API account permissions.</p>{/if}
        <div class="metrics">
          <div>Firmware<strong>{data.version||'—'}</strong>
            {#if available}<a href="#workloads/opnsense">Update available</a>
            {:else if data.firmware==='error'}<span class="warn">Check firmware</span>{/if}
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
  h2 { overflow-wrap: anywhere; }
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
