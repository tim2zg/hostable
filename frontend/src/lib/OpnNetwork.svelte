<script lang="ts">
  import {onMount} from 'svelte';
  import type {View} from './OpnDashboard.svelte';
  import {apiGet,ApiError} from './api';
  import Icon from './Icon.svelte';
  import {toasts} from './toast';

  export let view:View;
  export let permission:string;
  type Item = Record<string,string|number|boolean|null>;
  type Result = {items:Item[],total:number,at:number,truncated:boolean};
  type Guide = {title:string,caption:string,columns:string[],filter:string};
  const guides:Record<View,Guide> = {
    interfaces:{title:'Interfaces',caption:'Link status, addresses and cumulative traffic counters.',
      columns:['name','status','ipv4','ipv6','rx','tx'],filter:'status'},
    clients:{title:'Network devices',caption:'IPv4 neighbors in the ARP table. Entries can persist after a device disconnects.',
      columns:['hostname','ip','mac','interface','vendor','expires'],filter:'interface'},
    rules:{title:'Firewall rules',caption:'Rules visible through the filter API. Legacy and automatic rules may be absent.',
      columns:['description','action','interface','protocol','source','destination','enabled'],filter:'action'},
    aliases:{title:'Firewall aliases',caption:'Named groups used by firewall policy. Search by name, type or description.',
      columns:['name','type','description','enabled'],filter:'type'},
    services:{title:'System services',caption:'Current service states. Open a row for its identifier and lock status.',
      columns:['name','description','running','locked'],filter:'running'}
  };
  const labels:Record<string,string> = {
    name:'Name',device:'Device',status:'Link',ipv4:'IPv4',ipv6:'IPv6',vlan:'VLAN',mac:'MAC address',
    rx:'Received',tx:'Sent',ip:'IP address',hostname:'Hostname',interface:'Interface',vendor:'Vendor',expires:'Expires',
    action:'Action',enabled:'Status',direction:'Direction',protocol:'Protocol',source:'Source',source_port:'Source port',
    destination:'Destination',destination_port:'Destination port',description:'Description',log:'Logging',
    type:'Type',id:'Service ID',running:'State',locked:'Locked'
  };
  const flags:Record<string,[string,string]> = {enabled:['Enabled','Disabled'],running:['Running','Stopped'],log:['On','Off'],locked:['Yes','No']};
  const filterLabels:Record<string,string> = {status:'All links',interface:'All interfaces',action:'All actions',type:'All types',running:'All states'};
  const extras:Partial<Record<View,string[]>> = {interfaces:['device','mac','vlan'],rules:['direction','source_port','destination_port','log'],services:['id']};
  const guide=guides[view];
  const fields=[...guide.columns,...(extras[view] || [])];
  const size=25;
  let data:Result|undefined;
  let busy=false, error='', query='', filter='', page=0;
  let selected:Item|null=null;
  let list:HTMLDivElement;
  const controller=new AbortController();

  function bytes(num:number) {
    if (num < 1024) return num.toLocaleString()+' B';
    const step=Math.min(5,Math.floor(Math.log2(num)/10));
    return (num/1024**step).toLocaleString(undefined,{maximumFractionDigits:1})+' '+['B','KiB','MiB','GiB','TiB','PiB'][step];
  }
  function display(item:Item,key:string):string {
    const value=item[key];
    if (value == null || value==='') return '—';
    if (typeof value==='boolean') return flags[key]?.[value ? 0 : 1] ?? '—';
    return typeof value==='number' && (key==='rx' || key==='tx') ? bytes(value) : String(value);
  }
  function tone(item:Item,key:string) {
    if (!['status','running','action','enabled'].includes(key)) return '';
    const state=display(item,key).toLowerCase();
    if (['up','active','online','running','pass','enabled'].includes(state)) return 'ok';
    if (['down','no carrier','offline','stopped','block','reject'].includes(state)) return 'attention';
    return 'neutral';
  }
  function reset() {page=0; selected=null;}
  function clear() {query='';filter='';reset();}
  function move(by:number) {
    page+=by;
    selected=null;
    list.scrollIntoView({block:'start'});
  }
  async function copy(text:string) {
    try {await navigator.clipboard.writeText(text);toasts.add('Copied to clipboard','success');}
    catch {toasts.add('Clipboard unavailable. Select the value to copy it manually.','warn');}
  }
  async function refresh() {
    if (busy) return;
    busy=true;
    error='';
    try {
      const result:Result=await apiGet('/opnsense/network/'+view,controller.signal);
      if (!Array.isArray(result?.items) || !Number.isFinite(result.at)) throw new Error();
      data=result;
      reset();
    } catch (e) {
      if (controller.signal.aborted) return;
      error=e instanceof ApiError && /denied|privilege|permission/i.test(e.message)
        ? 'OPNsense denied access to this view.' : 'Could not load this view. Check firewall connectivity and API support.';
    } finally {busy=false;}
  }
  onMount(()=>{void refresh();return ()=>controller.abort();});
  $: items=data?.items ?? [];
  $: options=Array.from(new Set(items.map(row=>display(row,guide.filter)))).sort();
  $: terms=query.toLowerCase().trim().split(/\s+/).filter(Boolean);
  $: results=items.filter(row => (!filter || filter===display(row,guide.filter)) &&
    terms.every(term=>fields.some(key=>display(row,key).toLowerCase().includes(term))));
  $: offset=page*size;
  $: slice=results.slice(offset,offset+size);
</script>

<div class="panel network">
  <header>
    <div>
      <h2>{guide.title}{#if data}<span>{items.length.toLocaleString()}</span>{/if}</h2>
      <p>{guide.caption}</p>
    </div>
    <div class="tools">
      {#if data}<small>Updated {new Date(data.at*1000).toLocaleTimeString()}</small>{/if}
      <button disabled={busy} on:click={refresh}><Icon name="refresh" size={15}/>{busy ? 'Refreshing…' : 'Refresh'}</button>
    </div>
  </header>
  {#if error}
    <div role="alert">
      <strong>{error}</strong> Check the API account’s access to {permission} in OPNsense.
      {#if data} Showing the last successful reading.{/if}
    </div>
  {/if}
  {#if data}
    {#if data.truncated}
      <p class="warning">Showing the first {items.length} {data.total > items.length ? 'of '+data.total : 'entries'}. Search covers these entries only.</p>
    {/if}
    <div class="list" bind:this={list}>
      <div class="filters">
        <label class="finder">
          <Icon name="search" size={16}/>
          <input type="search" aria-label={'Search '+guide.title} placeholder={'Search '+guide.title.toLowerCase()} bind:value={query} on:input={reset}/>
        </label>
        <select aria-label={'Filter by '+labels[guide.filter]} bind:value={filter} on:change={reset}>
          <option value="">{filterLabels[guide.filter]}</option>
          {#each [...new Set([...options,...(filter?[filter]:[])])] as value}
            <option {value}>{value==='—'?'Unknown':value}</option>
          {/each}
        </select>
        {#if query || filter}<button on:click={clear}>Clear</button>{/if}
      </div>
      {#if results.length}
        <table>
          <thead><tr>{#each guide.columns as key}<th scope="col">{labels[key]}</th>{/each}</tr></thead>
          <tbody>
            {#each slice as row,i}
              <tr class:expanded={selected===row}>
                {#each guide.columns as key,j}
                  {@const value=display(row,key)}
                  {@const tint=tone(row,key)}
                  <td data-label={labels[key]}>
                    {#if j===0}
                      <button class="inspect" on:click={()=>selected=selected===row?null:row}
                        aria-expanded={selected===row} aria-label={'Inspect '+(row[key] || row.ip || row.device || 'entry '+(offset+i+1))}>
                        <Icon name={selected===row?'down':'chevron'} size={14}/>
                        <span>{row[key] || row.ip || row.device || 'Entry '+(offset+i+1)}</span>
                      </button>
                    {:else}
                      <span class={tint}>{value}</span>
                      {#if (key==='source' || key==='destination') && row[key+'_port']}
                        <small>Port {row[key+'_port']}</small>
                      {:else if key==='interface' && row.direction}
                        <small>{row.direction}</small>
                      {/if}
                    {/if}
                  </td>
                {/each}
              </tr>
              {#if selected===row}
                <tr class="detail"><td colspan={guide.columns.length}>
                  <dl>
                    {#each fields as key}
                      {@const text=display(row,key)}
                      <div>
                        <dt>{labels[key]}</dt>
                        <dd>
                          <span>{text}{#if (key==='rx'||key==='tx') && typeof row[key]==='number' && row[key]>=1024}{' ('+row[key].toLocaleString()+' bytes)'}{/if}</span>
                          {#if text!=='—' && typeof row[key]==='string'}
                            <button class="copy" on:click={()=>copy(text)} aria-label={'Copy '+labels[key]} title={'Copy '+labels[key]}><Icon name="copy" size={14}/></button>
                          {/if}
                        </dd>
                      </div>
                    {/each}
                  </dl>
                </td></tr>
              {/if}
            {/each}
          </tbody>
        </table>
      {:else}
        <p class="empty">{items.length?'No matching entries. Clear the filters or try another search.':'OPNsense reported no entries for this view.'}</p>
      {/if}
      <footer>
        <small role="status">{results.length ? (offset+1)+'–'+(offset+slice.length)+' of ' : ''}{results.length} {results.length===1?'entry':'entries'}</small>
        {#if results.length > size}
          <div class="tools">
            <button disabled={!offset} on:click={()=>move(-1)}>Previous</button>
            <button disabled={offset+size>=results.length} on:click={()=>move(1)}>Next</button>
          </div>
        {/if}
      </footer>
    </div>
  {:else if busy}
    <p class="empty" role="status">Requesting data from OPNsense…</p>
  {/if}
</div>

<style>
  .network { container-type:inline-size; overflow-wrap:anywhere }
  header,.tools,.filters,footer,.finder,dd { display:flex; align-items:center; gap:10px; flex-wrap:wrap }
  header,footer { justify-content:space-between }
  .tools { flex-shrink:0 }
  h2 span { font-size:13px; font-weight:500; color:var(--accent); margin-left:10px }
  p,small,dt { color:var(--muted) }
  p { font-size:13px }
  [role=alert],.warning { color:var(--warn); padding:14px 0 2px; font-size:13px }
  .filters { margin:18px 0 10px }
  .finder { flex:1 1 200px; position:relative; min-width:0 }
  .finder :global(svg) { position:absolute; left:12px; top:50%; transform:translateY(-50%); color:var(--muted); pointer-events:none }
  .finder input { width:100%; padding-left:36px }
  select { max-width:min(100%,270px) }
  .empty { text-align:center; padding:32px 6px; background:var(--bg); border-radius:8px; margin-top:18px }
  table { table-layout:fixed }
  th,td { padding:12px 8px; line-height:1.4 }
  th:first-child { width:20% }
  td small { display:block; margin-top:3px }
  .inspect,.copy { background:transparent; border:0; text-align:left; padding:4px; min-height:28px; color:var(--muted) }
  .inspect { max-width:100%; justify-content:flex-start; gap:4px; color:var(--text); margin-left:-6px }
  .inspect span { min-width:0 }
  .inspect :global(svg) { color:var(--accent) }
  .ok { color:var(--accent) }
  .attention { color:var(--warn) }
  .neutral { color:var(--muted) }
  .detail td,.expanded td { background:var(--raised) }
  dl { display:grid; gap:14px; padding:8px; grid-template-columns:repeat(auto-fit,minmax(min(180px,100%),1fr)) }
  dt { font-size:12px }
  dd { gap:4px; min-height:28px; flex-wrap:nowrap; font-family:var(--mono); font-size:12px }
  .copy { flex:none; min-width:30px }
  footer { padding-top:15px; border-top:1px solid var(--line) }
  @container (max-width:735px) {
    table,tbody { display:block }
    thead { position:absolute; width:1px; height:1px; overflow:hidden; clip-path:inset(50%) }
    tr { display:grid; grid-template-columns:repeat(2,minmax(0,1fr)); border-top:1px solid var(--line); padding:10px 0 }
    td { display:block; border:none; padding:6px 8px }
    td:first-child,.detail { grid-column:1/-1 }
    td:not(:first-child)::before { content:attr(data-label); display:block; color:var(--muted); font-size:12px; margin-bottom:2px }
    .expanded,.detail { background:var(--raised); padding:0 }
    .inspect,.copy { min-height:36px }
    .inspect { font-size:14px; width:100% }
    dl { padding:4px; gap:10px }
  }
  @container (max-width:470px) {
    .tools { justify-content:space-between; width:100% }
    .finder { flex-basis:100% }
    select { flex:1; max-width:100% }
  }
</style>
