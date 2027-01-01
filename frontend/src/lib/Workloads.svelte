<script lang="ts">
  import { onMount } from 'svelte';
  import { apiGet, apiPost, apiPut } from './api';
  import { readOnly } from './access';
  import { watchJob, type TaskEvent } from './jobs';
  import Icon from './Icon.svelte';
  import OmadaUpdate from './OmadaUpdate.svelte';
  import PortalUpdates from './PortalUpdates.svelte';
  import OpnFirmware from './OpnFirmware.svelte';
  import SecureWebApp from './SecureWebApp.svelte';

  type Revision = { vmid: number; image: string; pinned_image?: string; created_at: number };
  type Policy = {
    mode: string; script: string; restart_script: string; timeout_seconds: number;
    interval_hours: number; backup_storage?: string;
  };
  type Workload = {
    id: string; name: string; node: string; ip?: string; status: string; omada?: boolean;
    last_update_at?: number; last_update_error?: string; active: Revision; previous?: Revision[];
    operation?: string; update: Policy; health: { port?: number; http_path?: string; expected_status?: number };
  };
  type Preview = {
    plan: { id: string; mode: string; workload_id: string; pinned_image?: string; backup_storage?: string };
    update: Policy; volumes: { container: string; storage?: string; host?: string }[];
    root_disk: string; downtime: string; rollback: string;
  };
  type Database = { id: string; status: string; username: string; name: string };
  const tabs = [
    { name: 'Overview', path: '' },
    { name: 'Applications', path: 'apps' },
    { name: 'Portal updates', path: 'hostable' },
    { name: 'OPNsense', path: 'opnsense' }
  ];
  const controller = new AbortController();
  const get = (path: string) => apiGet(path, controller.signal);
  const route = () => window.location.hash.slice(1).split('/')[1] || '';
  const appPath = (id: string) => '/workloads/' + encodeURIComponent(id);
  const terminal = (state: string) => ['succeeded', 'failed', 'cancelled', 'interrupted'].includes(state);

  let section = route();
  let rows: Workload[] = [], reports: { id: string; alerts: string[] }[] = [];
  let selected: Workload | null = null;
  let loaded = false, loading = false, busy = false;
  let inventoryError = '', error = '', notice = '', log: string | null = null;
  let applications: Database[] = [], attachmentError = '', attachmentsFetched = false;
  let image = '', method = 'image', database = '', backupStorage = '';
  let mode = 'image', script = '', restart = '', interval = 0, timeout = 900;
  let port = 0, httpPath = '', expected = 200;
  let preview: Preview | null = null;
  let task = '', state = '', events: TaskEvent[] = [];
  let stopWatch: (() => void) | undefined;

  $: showingApps = !['hostable', 'opnsense'].includes(section);
  $: currentTab = showingApps && section ? 'apps' : section;
  $: visible = selected ? [selected] : rows;
  $: blocked = busy || loading || !!selected?.operation || (!!task && !terminal(state));

  // Only load attachment choices when managing an ordinary application.
  async function loadAttachments() {
    if (attachmentsFetched) return;
    attachmentsFetched = true;
    try {
      const items: Database[] = await get('/databases');
      const options: Database[][] = await Promise.all(items.filter(i => i.status === 'ready')
        .map(i => get('/databases/' + encodeURIComponent(i.id) + '/apps')));
      applications = options.flat().filter(a => a.status === 'ready');
    } catch {
      attachmentError = 'Database choices unavailable. Existing attachments are unchanged.';
    }
  }

  function select(row: Workload | null) {
    if (row?.id === selected?.id) {
      selected = row;
      return;
    }
    selected = row;
    preview = null;
    log = null;
    error = notice = database = '';
    method = 'image';
    if (!row || row.omada) return;
    image = row.active.image;
    backupStorage = row.update?.backup_storage || '';
    mode = row.update?.mode || 'image';
    script = row.update?.script || '';
    restart = row.update?.restart_script || '';
    interval = row.update?.interval_hours || 0;
    timeout = row.update?.timeout_seconds || 900;
    port = row.health?.port || 0;
    httpPath = row.health?.http_path || '';
    expected = row.health?.expected_status || 200;
    void loadAttachments();
  }

  function navigate() {
    section = route();
    if (section === 'hostable' || section === 'opnsense') {
      select(null);
      return;
    }
    if (!loaded) {
      void refresh();
      return;
    }
    const item = rows.find(w => encodeURIComponent(w.id) === section) || null;
    select(item);
    error = section && section !== 'apps' && !item ? 'The linked application is unavailable.' : '';
  }

  async function refresh() {
    if (loading) return;
    loading = true;
    inventoryError = '';
    try {
      const data = await get('/workloads');
      if (!Array.isArray(data)) throw new Error('Application inventory unavailable.');
      rows = data;
      loaded = true;
      preview = null;
      navigate();
      const health = rows.length ? await get('/monitoring').catch(() => []) : [];
      reports = Array.isArray(health) ? health : [];
    } catch (e: any) {
      inventoryError = e.message;
    } finally { loading = false; }
  }

  async function perform(action: (row: Workload, path: string) => Promise<void>) {
    if (busy || !selected) return;
    const row = selected;
    busy = true;
    error = notice = '';
    try { await action(row, appPath(row.id)); }
    catch (e: any) { if (row.id === selected?.id) error = e.message; }
    finally { busy = false; }
  }

  async function plan() {
    if (blocked) return;
    preview = null;
    await perform(async (row, path) => {
      const data: Preview = await apiPost(path + '/plan', {
        mode: method, image: method === 'image' ? image : null, backup_storage: backupStorage || null,
        database_id: method === 'image' || method === 'refresh_credentials' ? database || null : null
      });
      if (selected?.id === row.id && data.plan.workload_id === row.id) preview = data;
    });
  }

  function monitor(id: string) {
    if (controller.signal.aborted) return;
    stopWatch?.();
    task = id;
    events = [];
    state = 'queued';
    stopWatch = watchJob(id, (log, phase) => {
      events = log;
      state = phase;
      if (terminal(phase)) {
        stopWatch?.();
        void refresh();
      }
    });
  }
  async function apply() {
    const plan = preview?.plan;
    if ($readOnly || blocked || !plan || plan.workload_id !== selected?.id) return;
    await perform(async (_, path) => {
      const data = await apiPost(path + '/apply', { plan_id: plan.id });
      preview = null;
      monitor(data.task_id);
    });
  }
  async function policy() {
    if ($readOnly || blocked || (mode !== 'image' && interval > 0 && !port)) return;
    await perform(async (row, path) => {
      const updated: Workload = await apiPut(path + '/policy', {
        health: { port: port || null, http_path: port && httpPath || null, expected_status: port && httpPath ? expected : null },
        update: { mode, script, restart_script: restart, timeout_seconds: timeout, interval_hours: mode === 'image' ? 0 : interval, backup_storage: backupStorage || null }
      });
      rows = rows.map(w => w.id === row.id ? updated : w);
      if (row.id === selected?.id) {
        selected = updated;
        preview = null;
        interval = updated.update.interval_hours;
        notice = 'Maintenance policy saved.';
      }
    });
  }
  async function showLogs() {
    await perform(async (row, path) => {
      const data = await get(path + '/logs');
      if (row.id === selected?.id) log = data.output || 'No log entries returned.';
    });
  }
  onMount(() => {
    navigate();
    window.addEventListener('hashchange', navigate);
    return () => {
      controller.abort();
      stopWatch?.();
      window.removeEventListener('hashchange', navigate);
    };
  });
</script>

<header class="page-head">
  <div>
    <h1>Updates</h1>
    <p class="muted">Review application changes, Hostable releases and firewall firmware.</p>
  </div>
  <a href="#jobs" class="history"><Icon name="clock" size={15} /> Operation history</a>
</header>
<nav class="tabs" aria-label="Update categories">
  {#each tabs as tab}
    <a href={'#workloads' + (tab.path ? '/' + tab.path : '')}
       aria-current={currentTab === tab.path ? 'page' : undefined}>{tab.name}</a>
  {/each}
</nav>

<div class="stack">
  {#if task}
    <section class="panel">
      <div class="heading">
        <h2>Application update · {state}</h2>
        <a href={'#jobs/' + encodeURIComponent(task)}>View operation</a>
      </div>
      <pre role="status">{events.map(e => '[' + e.step + '] ' + e.message).join('\n')}</pre>
    </section>
  {/if}
  {#if showingApps}
    {#if section === 'apps'}<SecureWebApp />{/if}
    {#if selected}
      <a class="back" href="#workloads/apps"><Icon name="back" size={15} /> All applications</a>
    {/if}
    <section class="panel inventory" aria-labelledby="apps-title">
      <div class="heading">
        <Icon name="box" size={19} />
        <h2 id="apps-title">{selected ? selected.name : 'Managed applications'}</h2>
        <button class="secondary refresh" aria-label={loading ? 'Refreshing…' : 'Refresh'} disabled={busy || loading} on:click={refresh}>
          <Icon name="refresh" size={14} /> <span>{loading ? 'Refreshing…' : 'Refresh'}</span>
        </button>
      </div>
      {#if inventoryError}<p class="error" role="alert">{inventoryError}</p>{/if}
      {#if error}<p class="error" role="alert">{error}</p>{/if}
      {#if $readOnly && rows.length}
        <p class="muted">Proxmox access is read-only. Applying updates requires write access.</p>
      {/if}
      {#each visible as row (row.id)}
        {@const alerts = reports.find(r => r.id === row.id)?.alerts || []}
        <div class="app-row">
          <div class="identity">
            <div>
              {#if !selected}<strong>{row.name}</strong>{/if}
              <span class="muted">CT {row.active.vmid} · {row.node}{row.ip ? ' · ' + row.ip : ''}</span>
            </div>
            <span class="state" class:good={row.status === 'ready'}>{row.status}</span>
            {#if !row.omada && !selected}
              <button class="secondary" on:click={() => window.location.hash = 'workloads/' + encodeURIComponent(row.id)}>Manage updates</button>
            {/if}
          </div>
          {#if row.active.image}<code>{row.active.image}</code>{/if}
          {#if row.active.pinned_image}
            <details><summary>Image digest</summary><code>{row.active.pinned_image}</code></details>
          {/if}
          {#if row.last_update_error && !alerts.includes('Last update: ' + row.last_update_error)}<p class="error">{row.last_update_error}</p>{/if}
          {#each alerts as alert}<p class="error">{alert}</p>{/each}
          {#if row.omada}
            <OmadaUpdate id={row.id} operation={row.operation} refreshParent={() => void refresh()} />
          {:else if row.operation}
            <p>Review the <a href={'#jobs/' + encodeURIComponent(row.operation)}>current operation</a> before starting another update.</p>
          {/if}
        </div>
      {:else}
        {#if loaded && !inventoryError}
          <p class="muted">No applications tracked for updates yet. View existing <a href="#lxc">guests</a> or <a href="#catalog">deploy an application</a>.</p>
          <div class="actions">
            <a href="#converter">Docker to LXC <Icon name="arrow" size={14} /></a>
            <a href="#catalog/omada">Omada Controller <Icon name="arrow" size={14} /></a>
          </div>
        {/if}
      {/each}
    </section>

    {#if selected && !selected.omada}
      <section class="panel">
        <h2>Update preview</h2>
        <form on:submit|preventDefault={plan} on:input={() => preview = null} on:change={() => preview = null}>
          <fieldset class="fields" disabled={blocked}>
            <label>Update method
              <select bind:value={method}>
                <option value="image">Replace from an OCI image</option>
                <option value="recipe">Run configured package or shell update</option>
                <option value="rollback">Return to retained previous LXC</option>
                <option value="refresh_credentials">Refresh database credentials</option>
              </select>
            </label>
            {#if method === 'image'}
              <label>Image tag or digest<input required bind:value={image} /></label>
            {/if}
            {#if method === 'image' || method === 'refresh_credentials'}
              <label>Database attachment
                <select bind:value={database}>
                  <option value="">Keep existing attachment</option>
                  {#each applications as app}
                    <option value={app.id}>{app.name} / {app.username}</option>
                  {/each}
                </select>
              </label>
            {/if}
            <label>Proxmox backup storage<input bind:value={backupStorage} placeholder="Required for persistent volumes" /></label>
          </fieldset>
          {#if attachmentError}<p class="muted">{attachmentError}</p>{/if}
          <button class="primary" disabled={blocked}>Build update preview</button>
        </form>
        {#if preview}
          <div class="review">
            <h3>Ready to review · {preview.plan.mode}</h3>
            {#if preview.plan.pinned_image}<code>{preview.plan.pinned_image}</code>{/if}
            {#if preview.plan.backup_storage}<p>Backup destination · {preview.plan.backup_storage}</p>{/if}
            <p>{preview.root_disk}</p>
            <p>{preview.downtime}</p>
            <p>{preview.rollback}</p>
            {#if preview.plan.mode === 'recipe'}
              <p>Runs {preview.update.mode} inside CT {selected.active.vmid} with a rollback snapshot and a {preview.update.timeout_seconds} second timeout.</p>
              <pre>{preview.update.script}{'\n'}{preview.update.restart_script}</pre>
            {/if}
            <h3>Preserved mounts</h3>
            {#each preview.volumes as volume}
              <p>{volume.container} · {volume.storage || volume.host}</p>
            {:else}
              <p>No persistent mounts are declared.</p>
            {/each}
            <button class="primary" disabled={blocked || $readOnly} on:click={apply}>Apply reviewed update</button>
          </div>
        {/if}
        <details>
          <summary>Retained revisions · {selected.previous?.length || 0}</summary>
          {#each selected.previous || [] as rev}
            <p>CT {rev.vmid} · {rev.image} · {new Date(rev.created_at * 1000).toLocaleString()}</p>
          {:else}<p class="muted">No previous revision retained yet.</p>{/each}
        </details>
        <button class="secondary" disabled={busy} on:click={showLogs}>Read application logs</button>
        {#if log}<pre>{log}</pre>{/if}
      </section>

      <form class="panel" on:submit|preventDefault={policy} on:input={() => { notice = ''; preview = null; }}>
        <h2>Health and maintenance</h2>
        <fieldset disabled={blocked || $readOnly}>
          <div class="fields">
            <label>Health port · 0 disables<input type="number" min="0" max="65535" bind:value={port} required /></label>
            <label>HTTP health path (optional)<input bind:value={httpPath} disabled={!port} placeholder="/health" /></label>
            <label>Expected HTTP status<input type="number" min="200" max="399" bind:value={expected} disabled={!port || !httpPath} required /></label>
            <label>Update policy
              <select bind:value={mode}>
                <option value="image">Image replacement</option>
                <option value="apt">APT packages inside guest</option>
                <option value="apk">APK packages inside guest</option>
                <option value="shell">Application script inside guest</option>
              </select>
            </label>
            <label>Timeout in seconds<input type="number" min="30" max="3600" bind:value={timeout} required /></label>
            {#if mode !== 'image'}
              <label>Automatic interval in hours · 0 disables<input type="number" min="0" max="8760" bind:value={interval} required /></label>
            {/if}
            <label>Backup storage<input bind:value={backupStorage} placeholder="Required for persistent volumes" /></label>
          </div>
          {#if mode === 'shell'}
            <label>Administrator update script<textarea bind:value={script} required spellcheck="false" placeholder="/opt/application/bin/update --non-interactive"></textarea></label>
          {/if}
          {#if mode !== 'image'}
            <label>Restart procedure<textarea bind:value={restart} spellcheck="false" placeholder="systemctl restart hostable-app"></textarea></label>
            <p class="muted">Scripts run as root in this guest and require verified SSH access to the node. Automatic updates use this procedure with a recovery snapshot.</p>
          {:else}
            <p class="muted">Image replacements require a manual review. Saving this policy disables scheduled guest updates.</p>
          {/if}
          {#if mode !== 'image' && interval > 0}
            <p class="warn">{port ? 'This enables automatic updates every ' + interval + ' hours.' : 'Set a health port to enable automatic updates.'}</p>
          {/if}
          <button class="primary" disabled={mode !== 'image' && interval > 0 && !port}>Save policy</button>
        </fieldset>
        {#if notice}<p class="good" role="status">{notice}</p>{/if}
      </form>
    {/if}
  {/if}

  {#if !section || section === 'hostable'}<PortalUpdates />{/if}
  {#if !section || section === 'opnsense'}<OpnFirmware />{/if}
</div>

<style>
  .tabs, .heading, .history, .identity, .actions, .actions a, .back { display: flex; align-items: center; flex-wrap: wrap; gap: 10px; }
  .history, .actions a, .back { gap: 7px; width: fit-content; font-size: 13px; }
  .tabs { margin-bottom: 20px; border-bottom: 1px solid var(--line); gap: 0 22px; }
  .tabs a { font-size: 13px; font-weight: 500; color: var(--muted); text-decoration: none; padding: 10px 1px 12px; border-bottom: 2px solid transparent; margin-bottom: -1px; }
  .tabs a[aria-current] { border-color: var(--accent); color: var(--accent); }
  .tabs a:hover { color: var(--text); }
  .stack { display: grid; grid-template-columns: minmax(0, 1fr); gap: 16px; overflow-wrap: anywhere; }
  .stack .panel { margin: 0; padding: 20px 22px; min-width: 0; }
  h2 { margin: 0; font-size: 17px; font-weight: 600; letter-spacing: -.02em; }
  h3 { margin: 0 0 9px; font-size: 15px; }
  .heading h2, .identity div { margin-right: auto; }
  p { margin: 11px 0; font-size: 13px; line-height: 1.55; }
  .actions { gap: 12px 22px; margin-top: 18px; }
  .app-row { margin-top: 17px; border-top: 1px solid var(--line); padding-top: 17px; }
  .identity { gap: 10px 20px; }
  .identity div { display: flex; align-items: baseline; flex-wrap: wrap; gap: 4px 11px; }
  .identity .muted, .state { font-size: 13px; }
  .state { text-transform: capitalize; color: var(--muted); }
  .error { color: var(--danger); }
  .good { color: var(--accent); }
  .warn { color: var(--warn); }
  code { display: block; margin-top: 8px; font-size: 12px; color: var(--muted); }
  pre { white-space: pre-wrap; overflow-wrap: anywhere; overflow: auto; max-height: 320px; padding: 14px; border-radius: 8px; background: var(--bg); font-size: 12px; }
  details { margin: 18px 0; }
  .app-row details { margin: 8px 0; }
  summary { cursor: pointer; font-size: 13px; color: var(--muted); }
  summary:hover { color: var(--text); }
  fieldset { padding: 0; border: 0; min-width: 0; margin: 0; }
  .fields { display: grid; grid-template-columns: repeat(auto-fit, minmax(min(250px, 100%), 1fr)); gap: 14px; margin: 18px 0; }
  label { display: grid; gap: 7px; font-size: 13px; font-weight: 500; }
  input, select, textarea { width: 100%; min-width: 0; }
  textarea { min-height: 90px; margin: 0 0 14px; }
  .review { background: var(--raised); padding: 18px; margin: 18px 0; border-radius: 9px; }
  @media(max-width: 600px) {
    .stack .panel { padding: 17px; }
    .refresh { padding: 7px 10px; }
    .refresh span { display: none; }
    .tabs { gap: 0 14px; flex-wrap: nowrap; overflow-x: auto; white-space: nowrap; }
    .tabs a { font-size: 12px; }
  }
</style>
