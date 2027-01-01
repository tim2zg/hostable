<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { apiPost } from './api';
  import { stats, readOnly, refreshing, refreshStats, statsError, type Guest } from './access';
  import { toasts } from './toast';
  import Icon from './Icon.svelte';
  import GuestHistory from './GuestHistory.svelte';
  import GuestSnapshots from './GuestSnapshots.svelte';
  import GuestConsole from './GuestConsole.svelte';
  import GuestPower from './GuestPower.svelte';

  type Action = 'start' | 'stop' | 'restart';
  type Tab = 'resources' | 'snapshots' | 'console';
  const filters = ['All', 'Running', 'Stopped'] as const;
  const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: 'base' });
  const selectedId = () => Number(/^#lxc\/(\d+)$/.exec(location.hash)?.[1]) || null;
  const tags = (g: Guest) => g.tags?.split(/[,; ]+/).filter(Boolean) ?? [];
  const label = (g: Guest) => g.type === 'qemu' ? 'VM' : 'LXC';
  const status = (g: Guest) => g.template ? 'template' : g.status;
  const ratio = (used: number | null, total: number | null) => used != null && total && total > 0 ? used / total : null;
  const percent = (value: number | null) => value == null ? '—' : (value * 100).toFixed(1).replace(/\.0$/, '') + '%';
  const width = (value: number | null) => Math.min(100, Math.max(0, (value ?? 0) * 100)) + '%';
  function bytes(value: number | null) {
    if (value == null) return '—';
    if (!value) return '0 B';
    const i = Math.max(0, Math.min(Math.floor(Math.log2(value) / 10), 4));
    const n = value / (1024 ** i);
    return n.toFixed(i && n < 100 ? 1 : 0).replace(/\.0$/, '') + ' ' + ['B','KiB','MiB','GiB','TiB'][i];
  }
  function elapsed(seconds: number | null) {
    if (seconds == null) return '—';
    const hours = Math.floor(seconds / 3600);
    const minutes = Math.floor(seconds / 60) % 60;
    return hours >= 24 ? Math.floor(hours / 24) + 'd ' + hours % 24 + 'h'
      : hours ? hours + 'h ' + minutes + 'm' : minutes ? minutes + 'm' : seconds + 's';
  }

  let vmid = selectedId();
  let tab: Tab = 'resources';
  let query = '';
  let kind = 'all';
  let state: typeof filters[number] = 'All';
  let sort = 'id';
  let busy = '';
  let mutating = false;
  let heading: HTMLHeadingElement;
  function score(g: Guest, by: string) {
    if (status(g) !== 'running') return -1;
    if (by === 'memory') return ratio(g.mem, g.maxmem) ?? -1;
    if (by === 'disk') return ratio(g.disk, g.maxdisk) ?? -1;
    return g.cpu ?? -1;
  }

  $: all = $stats?.guests ?? [];
  $: guest = all.find(g => g.vmid === vmid);
  $: limited = $readOnly && guest?.canPower === true && !guest.template;
  $: powerCount = $readOnly ? all.filter(g => g.canPower === true && !g.template).length : 0;
  $: controlAvailable = !$readOnly && !$statsError && !busy && !mutating;
  $: canConsole = guest && guest.type === 'lxc' && status(guest) === 'running' && !$readOnly && !$statsError;
  $: if (tab === 'console' && !canConsole) tab = 'resources';
  $: terms = query.toLowerCase().trim().split(/\s+/).filter(Boolean);
  $: scope = all.filter(g => {
    if (kind === 'power') {
      if (!$readOnly || g.canPower !== true || g.template) return false;
    } else if (kind === 'hostable' ? !tags(g).includes('hostable') : kind !== 'all' && kind !== g.type) return false;
    if (!terms.length) return true;
    const text = [g.name, '#' + g.vmid, g.node, g.tags, label(g), status(g)].join(' ').toLowerCase();
    return terms.every(term => text.includes(term));
  });
  $: guests = scope
    .filter(g => state === 'All' || status(g) === state.toLowerCase())
    .sort((a, b) => sort === 'name' ? collator.compare(a.name, b.name)
      : sort === 'id' ? a.vmid - b.vmid : score(b, sort) - score(a, sort) || a.vmid - b.vmid);

  function reset() {
    query = '';
    kind = 'all';
    state = 'All';
  }

  async function power(target: Guest, action: Action) {
    if (!controlAvailable || target.type !== 'lxc' || target.template || target.vmid !== vmid) return;
    const identity = target.name + ' (LXC ' + target.vmid + ')';
    if (action !== 'start') {
      const verb = action === 'stop' ? 'Force stop' : 'Restart';
      if (!confirm(verb + ' ' + identity + '? Proxmox will halt the container immediately. Unsaved changes may be lost.')) return;
    }
    mutating = true;
    try {
      await apiPost('/lxcs/' + target.vmid + '/' + action, {});
      toasts.add(identity + ' ' + { start: 'started', restart: 'restarted', stop: 'stopped' }[action], 'success');
    } catch (e) {
      toasts.add(e instanceof Error ? e.message : 'Power operation failed.', 'error', 6000);
    } finally {
      try { await refreshStats(); } finally { mutating = false; }
    }
  }

  onMount(() => {
    const navigate = () => {
      vmid = selectedId();
      tab = 'resources';
      busy = '';
      void tick().then(() => heading?.focus());
    };
    window.addEventListener('hashchange', navigate);
    return () => window.removeEventListener('hashchange', navigate);
  });
</script>

<div class="guests">
  {#if vmid}
    <a class="back" href="#lxc"><Icon name="back" size={15} /> All guests</a>
  {/if}
  <header class="page-head">
    <div>
      <h1 tabindex="-1" bind:this={heading}>{vmid ? guest?.name || 'Guest ' + vmid : 'Guests'}</h1>
      {#if guest}
        <div class="context">
          <span class="status" class:running={status(guest) === 'running'}>{status(guest)}</span>
          <span>{label(guest)} {guest.vmid}</span>
          <span>{guest.node}</span>
          {#if status(guest) === 'running' && guest.uptime != null}<span>Up {elapsed(guest.uptime)}</span>{/if}
          {#each tags(guest) as tag}<span class="tag">{tag}</span>{/each}
        </div>
      {:else if !vmid && $stats}
        <p class="muted">{all.filter(g => g.type === 'lxc' && !g.template).length} containers
          · {all.filter(g => g.type === 'qemu' && !g.template).length} virtual machines
          {#if all.some(g => g.template)} · {all.filter(g => g.template).length} templates{/if}
        </p>
      {/if}
    </div>
    <div class="actions">
      <button class="secondary" on:click={refreshStats} disabled={$refreshing}>
        <Icon name="refresh" size={15}/>{$refreshing ? 'Refreshing…' : 'Refresh'}
      </button>
      {#if !vmid}
        <a class="primary" href="#converter"><Icon name="plus" size={16} /> New container</a>
      {:else if guest && limited}
        {#key guest.vmid}<GuestPower {guest} disabled={!!busy || mutating} />{/key}
      {:else if guest && guest.type === 'lxc' && !guest.template && !$readOnly}
        {#if guest.status === 'running'}
          <button class="secondary" disabled={!controlAvailable} on:click={() => guest && power(guest, 'restart')}>Restart</button>
          <button class="secondary stop" disabled={!controlAvailable} on:click={() => guest && power(guest, 'stop')}>
            <Icon name="stop" size={14} /> Stop
          </button>
        {:else if guest.status === 'stopped'}
          <button class="primary" disabled={!controlAvailable} on:click={() => guest && power(guest, 'start')}>
            <Icon name="play" size={14} /> Start
          </button>
        {/if}
      {/if}
    </div>
  </header>

  {#if $statsError}
    <div role="alert" class="notice error">
      <Icon name="alert" size={16} />
      <span>{$statsError} {#if $stats}Showing the last known values. Changes are paused.{/if}</span>
    </div>
  {/if}

  {#if !$stats}
    {#if !$statsError}<p role="status" class="muted">Loading guests…</p>{/if}
  {:else if vmid}
    {#if !guest}
      <div class="panel empty">Guest {vmid} is missing from the current inventory.</div>
    {:else}
      {@const running = status(guest) === 'running'}
      {@const lxc = guest.type === 'lxc' && !guest.template}
      <section class="panel resources" aria-label="Current resource use">
        {#each [
          { name: 'CPU', icon: 'cpu', value: running ? guest.cpu : null, info: guest.maxcpu != null ? guest.maxcpu + (guest.maxcpu === 1 ? ' core' : ' cores') : '' },
          { name: 'Memory', icon: 'memory', value: running ? ratio(guest.mem, guest.maxmem) : null, info: (running && guest.mem != null ? bytes(guest.mem) + ' / ' : '') + bytes(guest.maxmem) },
          { name: 'Disk', icon: 'disk', value: running ? ratio(guest.disk, guest.maxdisk) : null, info: (running && guest.disk != null ? bytes(guest.disk) + ' / ' : '') + bytes(guest.maxdisk) }
        ] as resource}
          <div>
            <span class="caption"><Icon name={resource.icon} size={15} />{resource.name}</span>
            <div class="value">
              <strong>{percent(resource.value)}</strong>
              <span>{resource.info}</span>
            </div>
            <span class="meter"><i class:high={(resource.value ?? 0) >= 0.9} style:width={width(resource.value)}></i></span>
          </div>
        {/each}
      </section>
      {@const transfers = [
        {label: 'Network in', value: guest.netin}, {label: 'Network out', value: guest.netout},
        {label: 'Disk read', value: guest.diskread}, {label: 'Disk written', value: guest.diskwrite}
      ]}
      {#if running && transfers.some(t => t.value != null)}
        <section class="transfers" aria-label="Guest I/O counters">
          <h2>Transfer totals</h2>
          <dl>
            {#each transfers as counter}
              <div><dt>{counter.label}</dt><dd>{bytes(counter.value ?? null)}</dd></div>
            {/each}
          </dl>
        </section>
      {/if}
      {#if limited}
        <div class="notice"><Icon name="shield" size={16} />
          <span>Limited power access. Only start and graceful shutdown are enabled for this guest. <a href="#settings">View access</a></span>
        </div>
      {:else if !lxc}
        <div class="notice"><Icon name="server" size={16} />Manage {guest.template ? 'templates' : 'virtual machines'} in Proxmox. Hostable shows their current resource use.</div>
      {:else if $readOnly}
        <div class="notice"><Icon name="settings" size={16} />This guest is read-only. Power controls, console access and snapshot changes are unavailable.</div>
      {/if}
      {#if lxc}
        <div class="panel detail">
          <div class="tabs" role="group" aria-label="Guest details">
            <button aria-pressed={tab === 'resources'} disabled={!!busy} on:click={() => tab = 'resources'}><Icon name="activity" size={15} />History</button>
            <button aria-pressed={tab === 'snapshots'} disabled={!!busy} on:click={() => tab = 'snapshots'}><Icon name="clock" size={15} />Snapshots</button>
            {#if canConsole}
              <button aria-pressed={tab === 'console'} disabled={!controlAvailable} on:click={() => tab = 'console'}><Icon name="terminal" size={15} />Console</button>
              {#if tab === 'console'}
                <button class="close" on:click={() => tab = 'resources'}><Icon name="close" size={15} />Disconnect</button>
              {/if}
            {/if}
          </div>
          {#if busy || mutating}
            <div class="pending" role="status">{busy || 'Waiting for Proxmox…'}</div>
          {/if}
          {#key guest.vmid}
            {#if tab === 'snapshots'}
              <GuestSnapshots vmid={guest.vmid} bind:busy disabled={mutating} />
            {:else if tab === 'console' && canConsole}
              <GuestConsole vmid={guest.vmid} />
            {:else}
              <GuestHistory vmid={guest.vmid} />
            {/if}
          {/key}
        </div>
      {/if}
    {/if}
  {:else}
    <div class="tools">
      <label class="search">
        <Icon name="search" size={16} />
        <input type="search" bind:value={query} aria-label="Search guests" placeholder="Search name, ID, node or tag" />
      </label>
      <select bind:value={kind} aria-label="Guest type">
        <option value="all">All guests</option>
        <option value="lxc">Containers</option>
        <option value="qemu">Virtual machines</option>
        <option value="hostable">Hostable tag</option>
        {#if powerCount || kind === 'power'}<option value="power">Power access ({powerCount})</option>{/if}
      </select>
      <select bind:value={sort} aria-label="Sort guests">
        <option value="id">Sort by ID</option>
        <option value="name">Name A–Z</option>
        <option value="cpu">Highest CPU</option>
        <option value="memory">Highest memory %</option>
        <option value="disk">Highest disk %</option>
      </select>
    </div>
    <section class="panel list" aria-label="Guest inventory">
      <div class="tabs" role="group" aria-label="Guest status">
        {#each filters as filter}
          <button aria-pressed={state === filter} on:click={() => state = filter}>
            {filter}
            <span>{filter === 'All' ? scope.length : scope.filter(g => status(g) === filter.toLowerCase()).length}</span>
          </button>
        {/each}
      </div>
      <div class="row labels" aria-hidden="true">
        <span>Guest</span><span>Status</span><span>CPU</span><span>Memory</span><span>Disk</span><span>Uptime</span>
      </div>
      {#each guests as g (g.vmid)}
        {@const running = status(g) === 'running'}
        <a class="row item" href={'#lxc/' + g.vmid}>
          <div class="identity">
            <span class="symbol"><Icon name={g.type === 'qemu' ? 'server' : 'box'} size={18} /></span>
            <div>
              <strong title={g.name}>{g.name || label(g) + ' ' + g.vmid}</strong>
              <span>{label(g)} {g.vmid} · {g.node}{#if $readOnly && g.canPower === true && !g.template} <b> · Power</b>{/if}</span>
            </div>
          </div>
          <span class="status" class:running>{status(g)}</span>
          <div class="field cpu"><span>CPU</span>{running ? percent(g.cpu) : '—'}</div>
          {#each [{ label: 'Memory', used: g.mem, total: g.maxmem }, { label: 'Disk', used: g.disk, total: g.maxdisk }] as resource}
            {@const fraction = running ? ratio(resource.used, resource.total) : null}
            <div class="field metric">
              <span>{resource.label}</span>
              <div>{running && resource.used != null ? bytes(resource.used) : '—'} <small>/ {bytes(resource.total)}</small></div>
              <span class="meter"><i class:high={(fraction ?? 0) >= 0.9} style:width={width(fraction)}></i></span>
            </div>
          {/each}
          <div class="field uptime"><span>Uptime</span>{running ? elapsed(g.uptime) : '—'}</div>
          <div class="open"><Icon name="chevron" size={16} /></div>
        </a>
      {:else}
        <div class="empty">
          {#if all.length}
            No guests match your filters.
            <button class="secondary" on:click={reset}>Clear filters</button>
          {:else}
            No guests are visible to this Proxmox account.
          {/if}
        </div>
      {/each}
    </section>
  {/if}
</div>

<style>
  .guests { container-type: inline-size; font-variant-numeric: tabular-nums; }
  .page-head, .actions, .context, .back, .caption, .value, .identity, .status, .notice, .tabs, .tabs button, a.primary, .empty, .symbol { display: flex; align-items: center; gap: 8px; }
  .page-head { flex-wrap: wrap; justify-content: space-between; gap: 18px; margin-bottom: 22px; }
  .page-head > div { min-width: 0; }
  .page-head h1 { margin: 0; overflow-wrap: anywhere; outline: 0; }
  .page-head p, .context { margin: 6px 0 0; font-size: 13px; }
  .context { flex-wrap: wrap; gap: 6px 14px; color: var(--muted); }
  .tag { background: var(--raised); color: var(--text); font-size: 12px; padding: 2px 6px; border-radius: 5px; overflow-wrap: anywhere; }
  .actions { flex-wrap: wrap; }
  a { text-decoration: none; }
  .back { width: fit-content; color: var(--muted); margin-bottom: 18px; font-size: 13px; }
  .back:hover { color: var(--accent); }
  a.primary { padding: 0 14px; min-height: 36px; border-radius: 8px; background: var(--accent); color: #10251b; font-size: 13px; font-weight: 600; }
  a.primary:hover { filter: brightness(1.08); }
  button.stop { color: var(--danger); }
  .notice { margin-bottom: 18px; color: var(--muted); font-size: 13px; overflow-wrap: anywhere; }
  .notice.error { color: var(--warn); }
  .identity b { font-weight: 500; color: var(--accent); }
  .transfers { display: flex; align-items: center; gap: 24px; margin: 0 0 18px; padding: 0 0 18px; border-bottom: 1px solid var(--line); }
  .transfers h2, dd { font-size: 13px; font-weight: 550; }
  dl { flex: 1; display: grid; grid-template-columns: repeat(4,minmax(0,1fr)); gap: 12px; }
  dt { font-size: 12px; color: var(--muted); margin-bottom: 3px; }
  .panel { background: var(--panel); border: 1px solid var(--line); padding: 0; margin: 0; overflow: hidden; border-radius: 12px; }
  .tools { display: grid; grid-template-columns: minmax(0, 1fr) auto auto; gap: 10px; margin-bottom: 18px; }
  .search { display: block; position: relative; }
  .search :global(svg) { color: var(--muted); position: absolute; top: 50%; transform: translateY(-50%); left: 12px; pointer-events: none; }
  .search input, select { width: 100%; min-width: 0; height: 38px; font-size: 13px; }
  .search input { padding-left: 36px; }
  .list, .detail { overflow: hidden; }
  .tabs { border-bottom: 1px solid var(--line); padding: 0 18px; gap: 20px; flex-wrap: wrap; row-gap: 0; }
  .tabs button { position: relative; background: none; border: none; padding: 14px 0; margin: 0; border-radius: 0; height: 48px; color: var(--muted); font-size: 13px; font-weight: 550; }
  .tabs button:hover, .tabs button[aria-pressed="true"] { color: var(--text); }
  .tabs button[aria-pressed="true"]::after { content: ''; position: absolute; bottom: -1px; left: 0; right: 0; height: 2px; background: var(--accent); }
  .tabs button span { font-size: 11px; padding: 1px 6px; background: var(--raised); color: var(--muted); border-radius: 5px; }
  .tabs button[aria-pressed="true"] span { color: var(--accent); }
  .tabs button.close { margin-left: auto; }
  .pending { padding: 10px 16px; background: var(--raised); color: var(--muted); font-size: 13px; }
  .row { display: grid; grid-template-columns: minmax(0, 2.3fr) minmax(82px, .9fr) minmax(50px, .6fr) repeat(2, minmax(118px, 1.42fr)) minmax(58px, .75fr) 16px; gap: 14px; align-items: center; padding: 13px 18px; }
  .labels { padding-block: 10px; color: var(--muted); font-size: 12px; }
  .item { color: var(--text); font-size: 13px; border-top: 1px solid var(--line); }
  .item:hover, .item:focus-visible { background: var(--raised); }
  .item:focus-visible, .tabs button:focus-visible { outline: 2px solid var(--accent); outline-offset: -2px; }
  .identity { gap: 12px; }
  .identity, .identity > div { min-width: 0; }
  .identity strong, .identity div span { display: block; white-space: nowrap; text-overflow: ellipsis; overflow: hidden; }
  .identity strong { font-size: 14px; font-weight: 550; }
  .identity div span { color: var(--muted); font-size: 12px; margin-top: 3px; }
  .symbol { border: 1px solid var(--line); border-radius: 8px; width: 34px; height: 34px; justify-content: center; flex-shrink: 0; color: var(--muted); }
  .item:hover .symbol, .item:hover .open { color: var(--accent); }
  .status { text-transform: capitalize; color: var(--muted); font-size: 12px; }
  .status::before { content: ''; width: 6px; height: 6px; background: currentColor; border-radius: 50%; }
  .running { color: var(--accent); }
  .open, .uptime { color: var(--muted); }
  .field > span:first-child { position: absolute; clip-path: inset(50%); overflow: hidden; white-space: nowrap; width: 1px; height: 1px; }
  .metric { font-size: 12px; min-width: 0; }
  .metric small { font-size: inherit; color: var(--muted); }
  .meter { display: block; height: 4px; border-radius: 3px; background: var(--line); overflow: hidden; }
  .meter i { display: block; height: 100%; background: var(--accent); border-radius: inherit; }
  .meter i.high { background: var(--warn); }
  .metric .meter { margin-top: 6px; width: 90%; }
  .empty { padding: 38px 16px; color: var(--muted); flex-wrap: wrap; gap: 12px; justify-content: center; }
  .resources { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); margin-bottom: 20px; }
  .resources > div { padding: 20px; }
  .resources > div + div { border-left: 1px solid var(--line); }
  .caption { color: var(--muted); font-size: 13px; }
  .value { flex-wrap: wrap; justify-content: space-between; align-items: baseline; margin: 12px 0; color: var(--muted); font-size: 12px; }
  .value strong { font-size: 23px; letter-spacing: -.03em; color: var(--text); font-weight: 550; }
  @container (max-width: 830px) {
    .row { grid-template-columns: minmax(0, 2fr) 78px 46px repeat(2, minmax(113px, 1.36fr)) 16px; gap: 10px; padding-inline: 14px; }
    .uptime, .labels span:last-child { display: none; }
    .resources > div { padding: 16px; }
  }
  @container (max-width: 660px) {
    .transfers { display: grid; gap: 12px; }
    dl { grid-template-columns: repeat(2,minmax(0,1fr)); }
    .tools { grid-template-columns: repeat(2, minmax(0, 1fr)); }
    .search { grid-column: 1 / -1; }
    .tools select { padding-inline: 8px; }
    .labels { display: none; }
    .item { grid-template-columns: minmax(40px, .52fr) repeat(2, minmax(0, 1fr)); grid-template-rows: auto auto; row-gap: 16px; position: relative; padding-block: 15px; }
    .identity { grid-column: 1 / 3; gap: 9px; }
    .status { justify-self: end; }
    .field > span:first-child { position: static; display: block; width: auto; height: auto; font-size: 11px; color: var(--muted); clip-path: none; margin-bottom: 4px; }
    .field { align-self: start; font-size: 12px; }
    .open { display: none; }
    .resources { grid-template-columns: 1fr; }
    .resources > div + div { border-left: none; border-top: 1px solid var(--line); }
    .resources > div { display: grid; grid-template-columns: 84px 1fr; align-items: center; }
    .value { margin: 0; gap: 4px; justify-content: flex-end; }
    .value strong { font-size: 17px; margin-right: auto; }
    .resources .meter { grid-column: 1 / -1; margin-top: 10px; }
    .tabs { gap: 0 14px; padding-inline: 14px; }
    .tabs button { font-size: 12px; gap: 5px; }
  }
  @container (max-width: 380px) {
    .detail .tabs :global(svg), .symbol { display: none; }
    .item { grid-template-columns: 48px repeat(2, minmax(0, 1fr)); gap: 12px 8px; }
    .metric small { display: block; }
    .tools select, .tabs button { font-size: 12px; }
  }
</style>
