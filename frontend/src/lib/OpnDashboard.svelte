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
  const controller = new AbortController();
  async function refresh(){
    if(busy)return;
    busy=true;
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
      <div class="actions"><a href="#workloads/opnsense">Firmware updates →</a>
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
    {:else if data}
      <div class="panel connection">
        <div class="row">
          <h2>Connect a firewall</h2>
          <span class="badge">Setup required</span>
        </div>
        <p class="muted">Track uptime, memory, gateway latency and firmware from Hostable.</p>
        <ol>
          <li>
            <strong>Create a dedicated OPNsense API account</strong>
            <p>Grant access to the dashboard, gateway status and firmware as needed. Generate an
              <a href="https://docs.opnsense.org/development/how-tos/api.html" target="_blank" rel="noreferrer">API key ↗</a>
              and keep the credentials file private.</p>
          </li>
          <li>
            <strong>Connect from the Hostable manager</strong>
            <p>Run this in the Hostable checkout. Replace the example URL and data directory with your own.</p>
            <pre>python3 scripts/connect-opnsense.py --data-dir /etc/hostable --url https://firewall.example.org</pre>
            <p>Enter the API key and secret when prompted. For a private CA, add <code>--ca-cert /path/to/ca.pem</code>.</p>
          </li>
          <li>
            <strong>Restart Hostable and refresh this page</strong>
            <p>Hostable reads <code>opnsense.json</code> at startup. Firmware installation stays disabled by default.</p>
          </li>
        </ol>
      </div>
    {:else if !error}
      <p class="muted" role="status">Checking firewall connection…</p>
    {/if}
  </section>
{/if}

<style>
  header, .summary, .row, .actions {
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
  h2, .connection { overflow-wrap: anywhere; }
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
  .connection ol { margin: 20px 0 0; padding: 0; list-style: none; counter-reset: step; }
  .connection li {
    position: relative;
    padding: 16px 0 0 40px;
    border-top: 1px solid var(--line);
    margin-top: 16px;
    counter-increment: step;
  }
  .connection li::before {
    content: counter(step);
    position: absolute;
    top: 16px;
    left: 0;
    display: grid;
    place-items: center;
    border-radius: 50%;
    width: 26px;
    height: 26px;
    background: var(--raised);
    color: var(--accent);
    font-weight: 600;
    font-size: 13px;
  }
  .connection p { color: var(--muted); margin: 5px 0 0; max-width: 76ch; }
</style>
