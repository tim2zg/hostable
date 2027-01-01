<script lang="ts">
  import {onMount} from 'svelte';
  import {apiGet} from './api';
  export let compact=false;

  type Gateway={name:string,address:string,state:string,delay:string,loss:string};
  type Snapshot={configured:boolean,origin:string,name:string,version:string,at:number,
    firmware:string,uptime:string,load:string,used:string,total:string,gateways:Gateway[],missing:string[]};
  let data:Snapshot|undefined;
  let busy=false, error='';
  const mb=(bytes:string)=>Math.round(Number(bytes)/1048576).toLocaleString();
  const metric=(value:string)=>value && value!=='~' ? value : '—';
  const healthy=(g:Gateway)=>['online','none'].includes(g.state?.toLowerCase());
  $: memory=data && Number(data.total)>0 && data.used!=null && isFinite(Number(data.used))
    ? Math.round(100*Number(data.used)/Number(data.total)) : null;
  $: online=(data?.gateways||[]).filter(healthy).length;
  $: available=['update','upgrade'].includes(data?.firmware||'');
  async function refresh(){
    if(busy)return;
    busy=true;
    try{data=await apiGet('/opnsense/dashboard');error='';}
    catch(e:any){error=e.message;}
    finally{busy=false;}
  }
  onMount(()=>{
    void refresh();
    const timer=setInterval(()=>{if(!document.hidden && data?.configured!==false)void refresh();},compact?60000:30000);
    return ()=>clearInterval(timer);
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
        {#if available}<a href="#settings/opnsense">Review firmware →</a>{/if}
      {/if}
    </div>
  {/if}
{:else}
  <section class="platform" aria-label="OPNsense dashboard">
    <header>
      <div><h1>OPNsense</h1><p class="muted">Firewall and gateway health</p></div>
      <div><a href="#settings/opnsense">Firmware updates →</a>
        <button class="secondary" disabled={busy} on:click={refresh}>{busy?'Refreshing…':'Refresh'}</button></div>
    </header>
    {#if error}<p class="error" role="alert">{error} {data?.configured?'Showing the last successful reading.':''}</p>{/if}
    {#if data?.configured}
      <div class="panel">
        <header>
          <div><h2>{data.name||'Firewall'}</h2>
            <span class="muted">Updated {new Date(data.at*1000).toLocaleTimeString()} · Refreshes every 30 seconds</span>
          </div>
          <a href={data.origin} target="_blank" rel="noreferrer">Open OPNsense ↗</a>
        </header>
        {#if data.missing.length}<p class="warn">Unavailable — {data.missing.join(', ')}. Check the API account permissions.</p>{/if}
        <div class="metrics">
          <div>Firmware<strong>{data.version||'—'}</strong>
            {#if available}<a href="#settings/opnsense">Update available</a>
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
    {:else if data}
      <div class="panel"><h2>Connect a firewall</h2>
        <p>Generate a dedicated OPNsense API key and download its credentials file. On the Hostable manager, run <code>python3 connect-opnsense.py</code> and restart Hostable.</p>
        <p>The connection uses <code>opnsense.json</code> in the manager data directory. Firmware installation is disabled by default.</p>
        <a href="https://docs.opnsense.org/development/how-tos/api.html" target="_blank" rel="noreferrer">OPNsense API setup ↗</a>
      </div>
    {/if}
  </section>
{/if}

<style>
  header,.summary{display:flex;align-items:center;justify-content:space-between;gap:1rem;flex-wrap:wrap}
  .summary{padding:1rem 1.3rem;border:1px solid #334155;background:#152236;border-radius:.75rem;margin:0 0 1rem;color:#cbd5e1}
  h1,h2,header p{margin:.25rem 0}
  h2{font-size:1.2rem;overflow-wrap:anywhere}
  a{color:#7dd3fc;text-underline-offset:.25em}
  button{margin-left:.7rem!important}
  .metrics{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(205px,100%),1fr));gap:1rem;margin-top:1.4rem}
  .metrics>div{background:#1e293b;border-radius:.65rem;padding:1.1rem;color:#a6b8ce;font-size:.9rem}
  strong{display:block;color:#f1f5f9;font-size:1.28rem;font-variant-numeric:tabular-nums;margin:.65rem 0;overflow-wrap:anywhere}
  progress{display:block;width:100%;height:.55rem;accent-color:#38bdf8;margin-bottom:.55rem}
  .warn{color:#fbbf24}.good{color:#5eead4}
  table{margin-top:.8rem;white-space:nowrap}
</style>
