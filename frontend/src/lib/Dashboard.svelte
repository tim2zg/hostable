<script lang="ts">
  import { onMount } from 'svelte';
  import { apiGet } from './api';
  import { stats, defaultNode, statsError, lastUpdate, refreshing, refreshStats, type Guest } from './access';
  import Icon from './Icon.svelte';
  import Sparkline from './Sparkline.svelte';
  import OpnDashboard from './OpnDashboard.svelte';
  import NodeTrends,{type Sample} from './NodeTrends.svelte';

  type Metric = 'cpu' | 'mem' | 'disk';
  type Rank = Metric | 'netin' | 'netout' | 'diskread' | 'diskwrite';
  type Task = {type:string; vmid?:number|null; starttime:number; endtime?:number|null; status?:string|null};
  type Activity = {data: Task[]|null; updates:{name:string;current:string|null;version:string}[]|null; pveVersion:string|null};
  const taskName: Record<string,string> = {
    vzstart:'Start container',vzstop:'Stop container',vzcreate:'Create container',vzdestroy:'Remove container',
    vzshutdown:'Shut down container',vzreboot:'Reboot container',vzdump:'Backup',vzrestore:'Restore container',
    qmstart:'Start VM',qmstop:'Stop VM',qmshutdown:'Shut down VM',qmreboot:'Reboot VM',qmcreate:'Create VM',
    qmigrate:'Migrate VM',aptupdate:'Refresh packages',vncshell:'Node shell',vncproxy:'Guest console',
    spiceproxy:'SPICE console',termproxy:'Terminal',download:'Download',imgcopy:'Copy image'
  };
  const taskTime = (t:number)=>new Date(t*1000).toLocaleString([],{month:'short',day:'numeric',hour:'2-digit',minute:'2-digit'});
  const successful = (t:Task)=>t.status==='OK';
  const pending = (t:Task)=>!t.endtime && (!t.status || t.status==='running');
  const thresholds = {cpu:90, mem:90, disk:85};
  const colors = {cpu:'var(--accent)', mem:'#8dbdff', disk:'#b4a4ff'};
  const names = {cpu:'CPU', mem:'Memory', disk:'Root disk'};
  const keys: Metric[] = ['cpu','mem','disk'];
  const percentage = (n: number | null) => n == null ? '—' : n.toFixed(n > 0 && n < 10 ? 1 : 0) + '%';
  function ratio(a?:number|null,b?:number|null) { return a != null && b != null && b>0 ? a*100/b : null; }
  function bytes(n?:number|null) {
    if (n == null) return '—';
    const unit = n >= 2**40 ? 4 : n >= 2**30 ? 3 : n >= 2**20 ? 2 : n >= 1024 ? 1 : 0;
    return +(n/1024**unit).toFixed(1) + ' ' + ['B','KiB','MiB','GiB','TiB'][unit];
  }
  function up(seconds?:number|null) {
    if (seconds == null) return '';
    const h = Math.floor(seconds/3600);
    return h >= 24 ? Math.floor(h/24) + 'd ' + h%24 + 'h' : h + 'h ' + Math.floor(seconds/60)%60 + 'm';
  }
  function measure(row: Guest,key: Rank) {
    if (row.status !== 'running') return null;
    if (key !== 'cpu' && key !== 'mem' && key !== 'disk') return row[key] ?? null;
    return key === 'cpu' ? ratio(row.cpu,1) : key === 'disk' ? ratio(row.disk,row.maxdisk) : ratio(row.mem,row.maxmem);
  }
  function detail(row: Guest,key: Rank) {
    if (key === 'cpu') return row.maxcpu == null ? '—' : row.maxcpu + ' vCPU';
    if (key === 'disk') return bytes(row.disk) + ' / ' + bytes(row.maxdisk);
    if (key==='mem') return bytes(row.mem) + ' / ' + bytes(row.maxmem);
    return key==='netin' || key==='netout' ? 'Network total' : 'Disk I/O total';
  }

  let points: Sample[] = [];
  let activity: Activity|null = null;
  let showTasks = false;
  let gateway = 'Checking connection…';
  let historyError = false;
  let manager: {current_version:string; update_available:boolean; checked_at:number; error?:string; latest?:{version:string}} | null = null;
  let appCount: number | null = null;
  let loading = false;
  let lastFetch = 0;
  const controller = new AbortController();
  const signal = controller.signal;
  let metric: Rank = 'mem';
  let type: 'all' | 'lxc' | 'qemu' = 'all';
  let selectedNode = '';

  $: nodes = $stats?.nodes ?? [];
  $: node = nodes.find(n => n.node === (selectedNode || $defaultNode)) ?? nodes[0];
  $: defaultView = node && (!$defaultNode || node.node === $defaultNode);
  $: guests = ($stats?.guests ?? []).filter(g => !g.template && g.node === node?.node);
  $: running = guests.filter(g => g.status === 'running');
  $: containers = guests.filter(g => g.type === 'lxc');
  $: vms = guests.filter(g => g.type === 'qemu');
  $: storage = ($stats?.storage ?? []).filter(s=>s.node===node?.node)
    .sort((a,b)=>(ratio(b.used,b.total)??101)-(ratio(a.used,a.total)??101));
  $: counter = !keys.includes(metric as Metric);
  $: items = guests.filter(g => type === 'all' || g.type === type)
    .sort((a,b) => (measure(b,metric) ?? -1) - (measure(a,metric) ?? -1) || a.vmid - b.vmid);
  $: ceiling = counter && items.length ? measure(items[0],metric) || 1 : 100;
  $: usage = {cpu:ratio(node?.cpu,1), mem:ratio(node?.mem,node?.maxmem), disk:ratio(node?.disk,node?.maxdisk)};
  $: series = {
    cpu:points.map(p => ratio(p.cpu,1)),
    mem:points.map(p => ratio(p.memused,p.memtotal)),
    disk:points.map(p => ratio(p.rootused,p.roottotal))
  };
  $: sub = {
    cpu: node?.maxcpu ? node.maxcpu + ' logical CPUs' : 'Capacity unknown',
    mem: bytes(node?.mem) + ' / ' + bytes(node?.maxmem),
    disk: bytes(node?.disk) + ' / ' + bytes(node?.maxdisk)
  };
  $: warnings = [
    ...nodes.filter(n => n.status === 'offline').map(n => ({name:n.node, text:'Node offline',href:'#settings'})),
    ...keys.filter(k => (usage[k] ?? 0) >= thresholds[k]).map(k => ({name:node?.node,text:names[k] + ' at ' + percentage(usage[k]),href:'#guests-by-usage', key:k})),
    ...running.flatMap(g => {
      const key = (measure(g,'disk') ?? 0) >= 85 ? 'disk' : (measure(g,'mem') ?? 0) >= 90 ? 'mem' : null;
      return key ? [{name:g.name,text:names[key]+' at '+percentage(measure(g,key)),href:'#lxc/'+g.vmid}] : [];
    })
  ];

  async function load() {
    if (loading || document.hidden || signal.aborted) return;
    loading = true;
    lastFetch = Date.now();
    await Promise.all([
      apiGet('/node/rrddata',signal).then(r => {
        points = Array.isArray(r.data) ? r.data.filter((p: Sample) => Number.isFinite(p.time)).slice(-61) : [];
        historyError = !points.length;
      }).catch(() => {historyError = true;points=[]}),
      apiGet('/node/activity',signal).then(r=>activity=r).catch(()=>activity=null),
      apiGet('/secureweb/status',signal).then(r=>{
        gateway = r.configured===false ? 'Connect a gateway' : r.connected ?
          (r.routes_source==='live' && Array.isArray(r.routes) ? r.routes.length+' active routes' : 'Connected') :
          r.configured ? 'Disconnected' : 'Status unavailable';
      }).catch(()=>gateway='Status unavailable'),
      apiGet('/manager/updates',signal).then(r => manager = r).catch(() => manager = null),
      apiGet('/workloads',signal).then(r => appCount = Array.isArray(r) ? r.length : null).catch(() => appCount = null)
    ]);
    loading = false;
  }
  function inspect(key:Metric) {
    metric = key;
    type = 'all';
    document.getElementById('guests-by-usage')?.scrollIntoView({block:'nearest'});
  }
  onMount(() => {
    void load();
    const visible = () => { if (Date.now() - lastFetch > 55000) void load(); };
    const timer = window.setInterval(visible,60000);
    document.addEventListener('visibilitychange',visible);
    return () => {
      window.clearInterval(timer);
      document.removeEventListener('visibilitychange',visible);
      controller.abort();
    };
  });
</script>

<div class="page-head">
  <div>
    <h1>Node overview</h1>
    <div class="status" class:online={node?.status==='online' && !$statsError}>
      <i></i>
      {#if nodes.length > 1}
        <select aria-label="Node" bind:value={selectedNode}>
          {#each nodes as n}<option value={n.node === $defaultNode ? '' : n.node}>{n.node}</option>{/each}
        </select>
      {:else}<strong>{node?.node || $defaultNode || 'Proxmox'}</strong>{/if}
      {$statsError ? 'Unavailable' : node?.status || 'Connecting'} {#if node?.uptime} · Up {up(node.uptime)}{/if}
    </div>
  </div>
  <div class="actions">
    {#if $lastUpdate}<small>Updated {new Date($lastUpdate).toLocaleTimeString([], {hour:'2-digit',minute:'2-digit',second:'2-digit'})}</small>{/if}
    <button title="Refresh overview" aria-label="Refresh overview" disabled={$refreshing || loading} on:click={()=>{ void refreshStats(); void load() }}><Icon name="refresh" size={16}/></button>
    <a class="primary" href="#converter"><Icon name="plus" size={16}/>Deploy LXC</a>
  </div>
</div>

<div class="metrics">
  {#each keys as key}
    {@const history = defaultView && !historyError && series[key].filter(v=>v!=null).length>1}
    <button class="metric" style:--tone={colors[key]} on:click={() => inspect(key)} title={'Rank guests by ' + names[key].toLowerCase()}>
      <span class="caption"><Icon name={key==='mem'?'memory':key} size={16}/> {names[key]} <small>{history ? '1h' : 'Now'}</small></span>
      <strong class:hot={(usage[key]??0) >= thresholds[key]}>{percentage(usage[key])}</strong>
      <span class="sub">{sub[key]}</span>
      {#if history}
        <span class="graph"><Sparkline values={series[key]} color={colors[key]}/></span>
      {:else}
        <span class="gauge">{#each Array(36) as _,i}<i class:filled={i < Math.round((usage[key]??0)*.36)}></i>{/each}</span>
      {/if}
    </button>
  {/each}
</div>
{#if historyError && defaultView}<small>Hourly history is unavailable. The gauges show the latest snapshot.</small>{/if}
{#if defaultView && node?.status==='online' && !historyError}
  <NodeTrends {points} {bytes}/>
{/if}
<div class="network-link"><OpnDashboard compact /></div>

<div class="columns">
  <div class="side">
  <section id="guests-by-usage" class="panel inventory">
    <div class="title">
      <h2>Guests <span>{running.length} of {guests.length} running</span></h2>
      <a href="#lxc">View all <Icon name="arrow" size={14}/></a>
    </div>
    <div class="options">
      <div class="tabs">
        <button aria-pressed={type==='all'} on:click={() => type='all'}>All</button>
        <button aria-pressed={type==='lxc'} on:click={() => type='lxc'}>LXC <span>{containers.filter(g=>g.status==='running').length}/{containers.length}</span></button>
        <button aria-pressed={type==='qemu'} on:click={() => type='qemu'}>VM <span>{vms.filter(g=>g.status==='running').length}/{vms.length}</span></button>
      </div>
      <select aria-label="Rank guests by usage" bind:value={metric}>
        <option value="mem">Memory</option><option value="cpu">CPU</option><option value="disk">Disk</option>
        <option value="netin">Network in</option><option value="netout">Network out</option>
        <option value="diskread">Disk read</option><option value="diskwrite">Disk write</option>
      </select>
    </div>
    {#if counter}<p class="hint">Cumulative bytes per running guest. Bars are relative to the highest total.</p>{/if}
    {#each items.slice(0,8) as guest (guest.vmid)}
      {@const value = measure(guest,metric)}
      <a href={'#lxc/'+guest.vmid} class="row" title={guest.name + ' · ' + guest.status + ' · ' + detail(guest,metric)}>
        <span class="symbol" class:online={guest.status==='running'}>
          <Icon name={guest.type==='lxc'?'box':'monitor'} size={17}/><i></i>
        </span>
        <span class="who"><strong>{guest.name}</strong>
          <small>{guest.type==='lxc'?'LXC':'VM'} {guest.vmid} · {guest.status}{guest.status==='running' && guest.uptime?' · '+up(guest.uptime):''}</small>
        </span>
        <span class="amount">{guest.status==='running' && value!=null ? detail(guest,metric) : '—'}</span>
        <span class="percent" class:hot={!counter && (value??0)>=thresholds[metric as Metric]}>
          {counter?bytes(value):percentage(value)}
          <span class="bar"><span style:width={Math.min(100*(value??0)/ceiling,100)+'%'}></span></span>
        </span>
        <Icon name="chevron" size={14}/>
      </a>
    {:else}
      <p class="empty">{!$stats ? $statsError ? 'Guest inventory unavailable.' : 'Loading guests…' : 'No matching guests on this node.'}</p>
    {/each}
    {#if items.length>8}<a class="all" href="#lxc">Browse all guests <Icon name="arrow" size={14}/></a>{/if}
  </section>
  {#if defaultView}
    <section class="panel activity">
      <div class="title"><h2>Recent Proxmox tasks</h2>
        {#if (activity?.data?.length??0)>5}<button class="more" on:click={()=>showTasks=!showTasks}>{showTasks?'Show less':'Show more'}</button>{/if}
      </div>
      {#each activity?.data?.slice(0,showTasks?25:5)??[] as task}
        {@const guest=guests.find(g=>g.vmid===task.vmid)}
        <div class="task">
          <span>
            <strong>{taskName[task.type] || task.type}</strong>
            {#if guest}<a href={'#lxc/'+guest.vmid}>{guest.name} · {guest.vmid}</a>
            {:else}<small>{task.vmid ? 'Guest '+task.vmid : node?.node}</small>{/if}
          </span>
          <small>{taskTime(task.starttime)}</small>
          <span class:warn={!successful(task) && !pending(task)} class:ok={successful(task)}>
            {successful(task)?'OK':pending(task)?'Running':task.status?.toLowerCase().startsWith('warn')?'Warning':task.status?'Failed':'Unknown'}
          </span>
        </div>
      {:else}
        <p class="empty">{activity?.data?'No recent tasks.':loading?'Loading tasks…':'Task history unavailable.'}</p>
      {/each}
    </section>
  {/if}
  </div>
  <div class="side">
    <section class="panel pressure">
      <div class="title"><h2>Needs attention</h2>{#if warnings.length}<span class="count">{warnings.length}</span>{/if}</div>
      {#each warnings.slice(0,5) as issue}
        {#if 'key' in issue}
          <button class="entry" on:click={()=>inspect(issue.key as Metric)}><Icon name="alert" size={16}/>
            <span><strong>{issue.name}</strong><small>{issue.text}</small></span><Icon name="chevron" size={14}/></button>
        {:else}
          <a class="entry" href={issue.href}><Icon name="alert" size={16}/>
            <span><strong>{issue.name}</strong><small>{issue.text}</small></span><Icon name="chevron" size={14}/></a>
        {/if}
      {:else}
        <p class="empty">{$statsError || !$stats ? 'Waiting for current readings.' : 'No high resource readings.'}</p>
      {/each}
      {#if warnings.length>5}<a class="all" href="#lxc">Inspect all guests <Icon name="arrow" size={14}/></a>{/if}
    </section>
    <section class="panel links">
      <div class="title"><h2>Maintenance</h2></div>
      {#if defaultView}
        <details class="packages">
          <summary><Icon name="server"/>
            <span><strong>{activity?.pveVersion?.replace(/^pve-manager\//,'PVE ').split('/')[0] || 'Proxmox VE'}</strong>
            <small>{activity?.updates ? activity.updates.length+' cached package update'+(activity.updates.length===1?'':'s') : 'Package list unavailable'}</small></span>
          </summary>
          <p class="hint">Last package list from Proxmox. Refresh and install from the node’s Updates page.</p>
          <div class="versions">
            {#each activity?.updates??[] as pkg}
              <span><strong>{pkg.name}</strong><small>{pkg.current ? pkg.current+' → ' : 'Available '}{pkg.version}</small></span>
            {/each}
          </div>
        </details>
      {/if}
      <a href="#workloads/hostable" class="entry"><Icon name="updates"/>
        <span><strong>Hostable</strong><small>{manager?.update_available ? 'Update available' : manager?.current_version || 'Check for updates'}</small></span><Icon name="chevron" size={14}/></a>
      <a href="#workloads/apps" class="entry"><Icon name="box"/>
        <span><strong>Application updates</strong><small>{appCount == null ? 'Review applications' : appCount + ' managed by Hostable'}</small></span><Icon name="chevron" size={14}/></a>
      <a href="#operations" class="entry"><Icon name="activity"/>
        <span><strong>Health & recovery</strong><small>Alerts and backup coverage</small></span><Icon name="chevron" size={14}/></a>
      <a href="#secureweb" class="entry"><Icon name="shield"/>
        <span><strong>SecureWeb</strong><small>{gateway}</small></span><Icon name="chevron" size={14}/></a>
    </section>
    <section class="panel">
      <div class="title"><h2>Storage pools <span>{storage.length}</span></h2></div>
      {#each storage as pool}
        {@const value=ratio(pool.used,pool.total)}
        <div class="pool" class:hot={value!=null && value>=85}>
          <div><strong>{pool.name}</strong><span class:warn={value==null}>{value==null?pool.status:percentage(value)}</span></div>
          {#if value!=null}<span class="bar"><span style:width={Math.min(100,value)+'%'}></span></span>{/if}
          <div><small>{pool.type || 'Storage'}{pool.shared?' · shared':''}</small>
            {#if pool.used!=null && pool.total!=null}<small>{bytes(Math.max(0,pool.total-pool.used))} free of {bytes(pool.total)}</small>{/if}
          </div>
        </div>
      {:else}
        <p class="empty">No storage reported for this node.</p>
      {/each}
    </section>
  </div>
</div>

<style>
  .status,.actions,.caption,.title,.title a,.options,.tabs,.all { display: flex; align-items: center; gap: 9px }
  .status { margin-top: 6px; color: var(--muted); font-size: 13px; gap: 7px }
  .status strong { color: var(--text) }
  .status select { padding: 1px 4px; font-size: 13px }
  i { display: inline-block; width: 7px; height: 7px; background: #77818a; border-radius: 50% }
  .online i { background: var(--accent) }
  .actions small, .caption small, .who small, .sub, small, .amount { color: var(--muted); font-weight: 400 }
  .actions small { margin-right: 4px }
  .actions button { padding: 8px }
  .metrics,.columns,.side { display: grid; gap: 16px; grid-template-columns: repeat(3,minmax(0,1fr)) }
  .metric { display: grid; grid-template-columns: minmax(0,1fr); background: var(--panel); border: 1px solid var(--line); border-radius: 11px; text-align: left; padding: 17px 19px 13px; overflow: hidden; gap: 3px }
  .metric:hover:enabled { background: #1b1f22 }
  .caption { color: #ccd3d8; font-size: 13px; gap: 8px }
  .caption :global(svg) { color: var(--tone) }
  .caption small { margin-left: auto; font-size: 11px }
  .metric strong { font-size: 30px; font-weight: 580; letter-spacing: -.04em; line-height: 1.25; margin-top: 7px }
  .sub { font-size: 12px }
  .graph,.gauge { display: block; height: 38px; margin-top: 8px }
  .gauge { display: flex; align-items: center; gap: 3px }
  .gauge i { width: 100%; border-radius: 2px; height: 20px; background: #33383e }
  i.filled { background: var(--tone) }
  .columns { grid-template-columns: minmax(0,2fr) minmax(262px,1fr); margin-top: 18px; align-items: start }
  .side { grid-template-columns: minmax(0,1fr) }
  .network-link { margin-top:16px }
  .network-link:empty { margin-top:0 }
  .hint { color:var(--muted); font-size:12px; padding:0 17px 12px }
  .pool,.task,.packages { padding:11px 17px; border-top:1px solid var(--line); font-size:13px }
  .pool div,.task,.packages summary { display:flex; align-items:center; justify-content:space-between; gap:9px; flex-wrap:wrap }
  .pool strong,.task span,.versions span { overflow-wrap:anywhere }
  .pool .bar { margin:7px 0; height:4px }
  .task span:first-child { margin-right:auto; display:grid; gap:1px }
  .task a { font-size:12px }
  .task span:last-child { min-width:56px; text-align:right }
  .ok { color:var(--accent) }
  .warn { color:var(--warn) }
  .more { font-size:12px; min-height:28px; padding:4px 8px }
  .packages summary { cursor:pointer; color:var(--muted); justify-content:start; gap:10px }
  .packages summary::after { content:'+'; margin-left:auto }
  .packages[open] summary::after { content:'−' }
  .packages small,.versions span { display:block }
  .packages .hint { padding:12px 0 0 }
  .versions { max-height:235px; overflow:auto }
  .versions span { padding-top:8px }
  .options { flex-wrap:wrap }
  .panel { padding: 0; overflow: hidden }
  .title { justify-content: space-between; padding: 17px 18px 13px }
  .title h2 { font-size: 16px }
  .title h2 span { font-size: 13px; color: var(--muted); margin-left: 4px; font-weight: 500 }
  .title a,.all { font-size: 12px; gap: 6px; font-weight: 550 }
  .options { justify-content: space-between; padding: 0 17px 13px }
  .tabs { gap: 2px }
  .tabs button,select { font-size: 12px; border-radius: 6px; min-height: 29px; padding: 5px 9px; cursor: pointer }
  .tabs button { background: none; border: none; color: var(--muted); gap: 5px }
  .tabs button span { font-size: 11px; color: var(--muted) }
  .tabs button[aria-pressed=true] { background: #30353a; color: var(--text) }
  .row,.entry { width: 100%; display: grid; grid-template-columns: 21px minmax(0,1fr) auto 77px 14px; gap: 13px; align-items: center; color: var(--muted); border: 0; border-top: 1px solid var(--line); border-radius: 0; padding: 11px 18px; font-size: 13px; background: none; text-align: left }
  .row:hover,.entry:hover,.entry:hover:enabled { background: var(--raised); text-decoration: none }
  .symbol { position: relative; width: 18px }
  .symbol i { position: absolute; bottom: -1px; right: -2px; width: 9px; height: 9px; border: 1.5px solid var(--panel) }
  .row strong,.entry strong,.entry small,.row small { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap }
  strong { color: var(--text); font-weight: 550 }
  .entry small,.row small { font-size: 12px; margin-top: 1px }
  .amount { font-size: 12px }
  .percent { color: var(--text); font-size: 12px; text-align: right }
  .bar,.bar span { display: block; border-radius: 2px; height: 4px }
  .bar { background: #353a3e; margin-top: 5px }
  .bar span { background: var(--accent) }
  .hot,.count,.entry :global(svg:first-child) { color: var(--warn) }
  .hot .bar span { background: var(--warn) }
  .entry { grid-template-columns: 17px minmax(0,1fr) 14px; padding: 14px 17px; gap: 10px }
  .links .entry :global(svg:first-child) { color: var(--muted) }
  .count { background: #392e21; padding: 1px 7px; font-size: 12px; border-radius: 5px }
  .empty,.all { padding: 16px 18px; border-top: 1px solid var(--line); font-size: 13px }
  .empty { color: var(--muted) }
  .all { justify-content: center }
  @media(max-width:1150px) { .amount { display: none } .row { grid-template-columns: 20px minmax(0,1fr) 72px 14px } }
  @media(max-width:745px) {
    .columns { display: flex; flex-direction: column; align-items: stretch }
    .metrics { gap: 8px }
    .metric { padding: 12px }
    .metric strong { font-size: 24px }
    .caption small,.actions small { display: none }
    .gauge { gap: 1px }
    .options { padding-inline: 10px }
    .tabs button { padding: 4px 7px }
    .network-link { margin-top:10px }
    .side { display:contents }
    .pressure { order:-2 }
    .inventory { order:-1 }
    .activity { order:2 }
    .entry { padding-block:10px }
    .row { padding-block:9px }
  }
  @media(max-width:540px) {
    .page-head { gap: 8px }
    .status { font-size: 11px; gap: 4px; flex-wrap: wrap }
    .metrics { grid-template-columns: 1fr }
    .metric { grid-template-columns: minmax(125px,1fr) 62px minmax(0,1fr); align-items:center; padding: 11px 14px; gap: 3px 8px }
    .metric strong { grid-area: 1 / 2 / 3 / 3; font-size: 20px; margin: 0 }
    .caption { gap: 6px }
    .graph,.gauge { grid-area: 1 / 3 / 3 / 4; height: 32px; margin: 0 }
    .sub { font-size: 11px }
    .actions { gap: 6px }
    .actions a { padding-inline: 8px; font-size: 12px }
    .row { gap: 9px; padding-inline: 14px }
  }
</style>
