<script lang="ts">
  import { onMount } from 'svelte';
  import Icon from './Icon.svelte';
  import { apiGet } from './api';
  import { readOnly, stats, statsError, defaultNode, refreshStats } from './access';

  type Pool = {
    storage: string; type: string; content: string; active: number | boolean; enabled?: number | boolean;
    avail?: number; total?: number;
  };
  type Preferences = { templates: string; disks: string; bridge: string };
  const keys = { templates: 'hostable_tpl_storage', disks: 'hostable_rootfs_storage', bridge: 'hostable_bridge' };
  const empty: Preferences = { templates: '', disks: '', bridge: '' };
  const fields = [
    { id: 'templates', title: 'Container templates' },
    { id: 'disks', title: 'Root disks' },
    { id: 'bridge', title: 'Network bridge' }
  ] as const;
  const readDefaults = (): Preferences => ({
    templates: localStorage.getItem(keys.templates) || '',
    disks: localStorage.getItem(keys.disks) || '',
    bridge: localStorage.getItem(keys.bridge) || ''
  });
  let stored = readDefaults(), draft = { ...stored };
  let saved = false, saveError = '';
  let pools: Pool[] = [], bridges: string[] = [];
  $: nodes = $stats?.nodes || [];
  $: powerGuests = $readOnly ? ($stats?.guests || []).filter(g => g.canPower === true && !g.template) : [];
  $: node = $defaultNode || nodes[0]?.node || '';
  let version = '', commit = '', firewall = '', gateway = '';
  let busy = false;
  let issues: string[] = [];
  const controller = new AbortController();
  $: unsaved = fields.some(({id}) => draft[id] !== stored[id]);
  const usable = (pool: Pool) => pool.active !== 0 && pool.active !== false && pool.enabled !== 0 && pool.enabled !== false;
  $: available = pools.filter(usable);
  $: choices = {
    templates: available.filter(p => p.content?.split(',').includes('vztmpl')).map(p => p.storage),
    disks: available.filter(p => p.content?.split(',').includes('rootdir')).map(p => p.storage),
    bridge: bridges
  };
  const capacity = (bytes: number) => (bytes / (1024 ** 3)).toLocaleString(undefined, {maximumFractionDigits: 1}) + ' GiB';
  function save() {
    try {
      for (const {id} of fields) {
        if (draft[id]) localStorage.setItem(keys[id], draft[id]);
        else localStorage.removeItem(keys[id]);
      }
      stored = { ...draft };
      saved = true;
      saveError = '';
    } catch {
      saveError = 'Allow local storage in this browser to save your preferences.';
    }
  }
  async function refresh() {
    if (busy) return;
    busy = true;
    issues = [];
    async function load(path: string, name: string, apply: (value: any) => void) {
      try { apply(await apiGet(path, controller.signal)); }
      catch { if (!controller.signal.aborted) issues = [...issues, name]; }
    }
    // A slow or disconnected integration must not delay storage selections.
    await Promise.all([
      load('/node/storages', 'Storage', data => pools = data.data || []),
      load('/node/bridges', 'Bridges', data => bridges = Array.isArray(data) ? data : []),
      load('/health', 'Hostable', data => {
        version = data.version || '';
        commit = /^[0-9a-f]{7,40}$/i.test(data.commit) ? data.commit.slice(0, 7) : '';
      }),
      load('/opnsense/dashboard', 'OPNsense', data => {
        firewall = data.configured ? data.name || data.version || 'Connected' : 'Not connected';
      }),
      load('/secureweb/status', 'SecureWeb', data => {
        gateway = !data.configured ? 'Not connected' : data.connected
          ? data.active_routes + (data.active_routes === 1 ? ' route' : ' routes') : 'Offline';
      })
    ]);
    busy = false;
  }
  onMount(() => { void refresh(); return () => controller.abort(); });
</script>

<header class="page-head">
  <div>
    <h1>Settings</h1>
    <p class="muted">Deployment defaults, storage and connected services.</p>
  </div>
  <button class="secondary refresh" aria-label={busy ? 'Refreshing…' : 'Refresh'} disabled={busy} on:click={() => { void refreshStats(); void refresh(); }}>
    <Icon name="refresh" size={15} /> <span>{busy ? 'Refreshing…' : 'Refresh'}</span>
  </button>
</header>
{#if issues.length}
  <p role="alert" class="issue">Couldn’t refresh {issues.join(', ')}. Previous readings may be out of date.</p>
{/if}

<div class="layout">
  <form class="panel defaults" on:submit|preventDefault={save}>
    <div class="heading">
      <h2>Deployment defaults</h2>
      <span class="muted">This browser</span>
    </div>
    <p class="muted">New deployments use these choices when available. Saved drafts keep their own settings.</p>
    <div class="fields">
      {#each fields as field}
        {@const options = choices[field.id]}
        <label>
          <span>{field.title}</span>
          <select bind:value={draft[field.id]} on:change={() => saved = false}>
            <option value="">Automatic{options.length ? ' · ' + options[0] : ''}</option>
            {#if draft[field.id] && !options.includes(draft[field.id])}
              <option value={draft[field.id]} disabled>{draft[field.id]}{busy ? '' : ' · Unavailable'}</option>
            {/if}
            {#each options as name}
              <option value={name}>{name}</option>
            {/each}
          </select>
        </label>
      {/each}
    </div>
    {#if saveError}<p role="alert" class="error">{saveError}</p>{/if}
    <div class="actions">
      <button type="submit" class="primary" disabled={!unsaved}>Save defaults</button>
      {#if unsaved}
        <button type="button" class="secondary" on:click={() => { draft = {...stored}; saved = false; }}>Discard</button>
      {:else if saved}
        <span role="status"><Icon name="check" size={16} /> Saved</span>
      {/if}
      {#if draft.templates || draft.disks || draft.bridge}
        <button type="button" class="reset" on:click={() => { draft = {...empty}; saved = false; }}>Reset to automatic</button>
      {/if}
    </div>
  </form>

  <section class="panel services">
    <h2>Connections</h2>
    <a href="#dashboard">
      <Icon name="server" size={18} />
      <div><strong>Proxmox VE</strong>
        <span>{$statsError ? 'Unavailable' : node ? node + ' · ' + (nodes.find(n => n.node === node)?.status || 'Unknown') : busy ? 'Connecting…' : 'No node found'}</span>
      </div>
      {#if $readOnly}<span class="locked"><Icon name={powerGuests.length ? 'shield' : 'lock'} size={13} /> {powerGuests.length ? 'Limited power' : 'Read-only'}</span>{/if}
      <Icon name="chevron" size={15} />
    </a>
    <a href="#opnsense">
      <Icon name="shield" size={18} />
      <div><strong>OPNsense</strong>
        <span>{issues.includes('OPNsense') ? 'Unavailable' : firewall || 'Checking…'}</span>
      </div>
      <Icon name="chevron" size={15} />
    </a>
    <a href="#secureweb">
      <Icon name="network" size={18} />
      <div><strong>SecureWeb</strong>
        <span>{issues.includes('SecureWeb') ? 'Unavailable' : gateway || 'Checking…'}</span>
      </div>
      <Icon name="chevron" size={15} />
    </a>
    <a href="#workloads/hostable">
      <Icon name="updates" size={18} />
      <div><strong>Portal updates</strong>
        <span>Hostable {version}{commit ? ' · ' + commit : ''}</span>
      </div>
      <Icon name="chevron" size={15} />
    </a>
  </section>

  {#if powerGuests.length}
    <section class="panel scope">
      <div class="heading">
        <h2>Guest power access</h2>
        <span class="muted">{powerGuests.length} {powerGuests.length === 1 ? 'guest' : 'guests'}</span>
      </div>
      <p>Start or request a graceful shutdown for these guests. All other Proxmox actions stay read-only.</p>
      <div class="grid">
        {#each powerGuests as guest (guest.vmid)}
          <a href={'#lxc/' + guest.vmid} title={guest.name + ' · ' + guest.status}>
            <Icon name={guest.type === 'qemu' ? 'monitor' : 'box'} size={15}/>
            <span><strong>{guest.name}</strong>{guest.type === 'qemu' ? 'VM' : 'LXC'} {guest.vmid} · {guest.node}</span>
            <Icon name="chevron" size={14}/>
          </a>
        {/each}
      </div>
    </section>
  {/if}

  <section class="panel storage">
    <div class="heading">
      <h2>Storage pools</h2>
      {#if node}<span class="muted">{node}</span>{/if}
    </div>
    {#each pools as pool (pool.storage)}
      {@const active = usable(pool)}
      {@const use = (pool.content || '').split(',')}
      {@const kinds = [use.includes('rootdir') && 'Root disks', use.includes('vztmpl') && 'Templates', use.includes('backup') && 'Backups'].filter(Boolean)}
      <div class="storage-row">
        <strong><Icon name="disk" size={16} />{pool.storage}</strong>
        <span class="muted">{kinds.join(' · ') || pool.type}</span>
        {#if active && pool.total && pool.total > 0 && pool.avail != null}
          <progress aria-label={pool.storage + ' free'} title={capacity(pool.avail) + ' free of ' + capacity(pool.total)} max={pool.total} value={pool.avail}></progress>
          <span class="amount">{capacity(pool.avail)} free</span>
        {:else}
          <span class="amount" class:issue={!active}>{active ? 'Capacity unknown' : 'Inactive'}</span>
        {/if}
      </div>
    {:else}
      <p class="muted">{busy ? 'Reading storage…' : 'No storage information available.'}</p>
    {/each}
  </section>
</div>

<style>
  .layout { display: grid; grid-template-columns: minmax(0, 1.5fr) minmax(285px, 1fr); gap: 18px; }
  .layout .panel { margin: 0; min-width: 0; padding: 22px; }
  h2 { margin: 0; font-size: 17px; font-weight: 600; letter-spacing: -.02em; }
  .heading, .actions, .locked, .services a, [role=status], .storage strong { display: flex; align-items: center; gap: 9px; }
  .heading { justify-content: space-between; flex-wrap: wrap; }
  .heading .muted, .locked { font-size: 12px; }
  .defaults, .services { display: flex; flex-direction: column; }
  .defaults p { margin: 9px 0 0; font-size: 13px; line-height: 1.6; }
  .fields { display: grid; gap: 14px; margin: 22px 0; }
  label { display: grid; grid-template-columns: 40% minmax(0, 1fr); align-items: center; gap: 8px; font-size: 13px; font-weight: 500; }
  select { width: 100%; min-width: 0; }
  .actions { margin-top: auto; padding-top: 17px; border-top: 1px solid var(--line); flex-wrap: wrap; }
  .actions .reset { margin-left: auto; background: transparent; color: var(--muted); font-size: 12px; border: 0; padding-inline: 0; }
  .actions .reset:hover, [role=status], .services a:hover, .services a:hover strong { color: var(--accent); }
  .services h2 { margin-bottom: 8px; }
  .scope { grid-column: 1 / -1; }
  .scope p { font-size: 13px; color: var(--muted); margin: 6px 0 16px; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(min(100%, 190px), 1fr)); gap: 5px 18px; }
  .scope a { display: flex; align-items: center; gap: 9px; padding: 9px 2px; border-top: 1px solid var(--line);
    font-size: 12px; color: var(--muted); text-decoration: none; }
  .scope a:hover, .scope a:hover strong { color: var(--accent); }
  .scope a span { overflow-wrap: anywhere; min-width: 0; flex: 1; }
  .scope a strong { display: block; font-size: 13px; overflow-wrap: anywhere; }
  @media (min-width: 360px) and (max-width: 480px) {
    .grid { grid-template-columns: repeat(2, minmax(0,1fr)); gap: 5px 14px; }
    .scope a :global(svg:last-child) { display: none; }
  }
  .services a { text-decoration: none; flex: 1; gap: 14px; padding: 13px 0; color: var(--muted); }
  .services a + a, .storage-row { border-top: 1px solid var(--line); }
  .services a:last-child, .storage-row:last-child { padding-bottom: 0; }
  .services a div { margin-right: auto; display: grid; gap: 3px; font-size: 12px; min-width: 0; overflow-wrap: anywhere; }
  strong { font-size: 14px; font-weight: 550; color: var(--text); }
  .locked { gap: 5px; white-space: nowrap; }
  .storage { grid-column: 1 / -1; }
  .storage .heading { margin-bottom: 16px; }
  .storage-row { display: grid; align-items: center; grid-template-columns: minmax(0, 1fr) minmax(0, 1.7fr) minmax(80px, 1fr) 130px; gap: 12px; font-size: 13px; padding: 15px 0; overflow-wrap: anywhere; }
  progress { width: 100%; height: 6px; border: 0; border-radius: 6px; overflow: hidden; background: var(--raised); accent-color: var(--accent); }
  progress::-webkit-progress-bar { background: var(--raised); }
  progress::-webkit-progress-value { background: var(--accent); border-radius: 6px; }
  .amount { grid-column: -2; text-align: right; font-variant-numeric: tabular-nums; }
  .issue { color: var(--warn); }
  @media (max-width: 1020px) {
    .layout { grid-template-columns: 1fr; }
  }
  @media (max-width: 620px) {
    .page-head { position: relative; }
    .page-head p { margin-top: 12px; }
    .refresh { position: absolute; right: 0; top: 0; padding: 7px 10px; }
    .refresh span { display: none; }
    .layout .panel { padding: 17px; }
    label { grid-template-columns: 1fr; }
    .storage-row { grid-template-columns: minmax(0, 1fr) auto; gap: 8px; }
    .storage-row .muted { grid-column: 1/-1; grid-row: 2; }
    .storage-row progress { grid-column: 1/-1; grid-row: 3; }
    .amount { grid-row: 1; }
  }
</style>
