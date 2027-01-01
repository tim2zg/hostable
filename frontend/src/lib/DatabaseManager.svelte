<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import { readOnly } from './access';
  let loading = true, discovering = false;
  import { apiGet, apiPost, apiPut } from './api';
  import { infrastructure, watchJob, type Infrastructure, type TaskEvent } from './jobs';
  let instances: any[] = []; let selected: any = null; let apps: any[] = []; let backups: any[] = []; let activeApp: any = null;
  let infra: Infrastructure = {nodes:[],root:[],templates:[],bridges:[]}; let templates: any[] = [];
  let creating = false; let name = ''; let node = ''; let storage = ''; let bridge = ''; let template = ''; let ip = ''; let gateway = ''; let size = 16;
  let cidrs = ''; let interval = 24; let retention = 7; let appName = ''; let username = ''; let error = ''; let busy = false;
  let credentials: any = null; let task = ''; let jobStatus = ''; let events: TaskEvent[] = []; let cancel: (() => void) | undefined;
  let restoring: any = null; let target = ''; let restoreName = ''; let restoreUser = '';
  const access = () => cidrs.split(/[\s,]+/).filter(Boolean);
  async function refresh() {
    loading = true;
    try { instances = await apiGet('/databases'); error = ''; }
    catch (e: any) { error = e.message; }
    finally { loading = false; }
  }

  function clearDetails() {
    credentials = null;
    activeApp = null;
    backups = [];
    restoring = null;
  }

  function toggleCreation() {
    if ($readOnly || busy || discovering) return;
    creating = !creating;
    selected = null;
    clearDetails();
    cidrs = '';
    interval = 24;
    retention = 7;
    if (creating) void discover(node);
  }

  async function discover(requested: string) {
    discovering = true;
    error = '';
    templates = [];
    template = '';
    try {
      infra = await infrastructure(requested);
      node = requested || infra.defaultNode || infra.nodes[0] || '';
      storage = infra.root[0] || '';
      bridge = infra.bridges[0] || '';
      const available = await apiGet('/node/templates?node=' + encodeURIComponent(node));
      templates = available.filter((t: any) => /debian-(12|13)-/.test(t.volid));
      template = templates[0]?.volid || '';
    } catch (e: any) { error = e.message; }
    finally { discovering = false; }
  }

  async function select(instance: any) {
    clearDetails();
    const path = '/databases/' + instance.id;
    [selected, apps] = await Promise.all([apiGet(path), apiGet(path + '/apps')]);
    cidrs = selected.allowed_cidrs.join('\n');
    interval = selected.backup_interval_hours;
    retention = selected.retention_count;
    error = '';
  }

  function monitor(id: string) {
    cancel?.();
    task = id;
    jobStatus = 'queued';
    events = [];
    cancel = watchJob(id, (ev, status) => {
      events = ev;
      jobStatus = status;
      if (['succeeded', 'failed', 'interrupted', 'cancelled'].includes(status)) {
        cancel?.();
        void refresh();
        if (selected && !busy) void perform(() => select(selected));
      }
    });
  }
  async function perform(action: () => Promise<void>) { error = ''; busy = true; try { await action(); } catch(e: any) { error = e.message; } finally { busy = false; } }
  async function create() { if ($readOnly || discovering) return; await perform(async () => { const r = await apiPost('/databases',{name,node,ostemplate:template,storage,bridge,ip_address:ip,gateway:gateway || null,data_size_gb:size,allowed_cidrs:access(),backup_interval_hours:interval,retention_count:retention}); creating = false; monitor(r.task_id); await refresh(); }); }
  async function addApp() { await perform(async () => { await apiPost('/databases/' + selected.id + '/apps',{name:appName,username}); appName = ''; username = ''; await select(selected); }); }
  async function reveal(app: any) { await perform(async () => { clearDetails(); credentials = await apiPost('/databases/apps/' + app.id + '/credentials',{}); activeApp = app; backups = await apiGet('/databases/apps/' + app.id + '/backups'); }); }
  async function showBackups(app: any) { await perform(async () => { clearDetails(); activeApp = app; backups = await apiGet('/databases/apps/' + app.id + '/backups'); }); }
  async function backup(app: any) { await perform(async () => { const r = await apiPost('/databases/apps/' + app.id + '/backups',{}); monitor(r.task_id); }); }
  async function rotate(app: any) { if (!confirm('Rotate this password? Update applications with the new credential afterwards.')) return; await perform(async () => { await apiPost('/databases/apps/' + app.id + '/rotate',{}); await reveal(app); }); }
  async function revoke(app: any) { if (!confirm('Revoke new connections for ' + app.name + '? Its data is preserved.')) return; await perform(async () => { await apiPost('/databases/apps/' + app.id + '/revoke',{}); credentials = null; await select(selected); }); }
  async function retire() { if ($readOnly || !confirm('Stop and retire this database instance? Its LXC, data volume and backups will be retained.')) return; await perform(async () => { await apiPost('/databases/' + selected.id + '/retire',{}); await refresh(); await select(selected); }); }
  async function saveAccess() { await perform(async () => { selected = await apiPut('/databases/' + selected.id + '/access',{allowed_cidrs:access(),backup_interval_hours:interval,retention_count:retention}); }); }
  async function restore() { await perform(async () => { const r = await apiPost('/databases/backups/' + restoring.id + '/restore',{target_instance_id:target,name:restoreName,username:restoreUser}); restoring = null; monitor(r.task_id); }); }
  function downloadCertificate() { const a = document.createElement('a'); const url = URL.createObjectURL(new Blob([credentials.ca_certificate],{type:'application/x-pem-file'})); a.href = url; a.download = 'hostable-database.crt'; a.click(); URL.revokeObjectURL(url); }
  onMount(() => void refresh());
  onDestroy(() => cancel?.());
</script>

<section class="platform">
  <header class="page-head">
    <div>
      <h1>Databases</h1>
      <p class="muted">Managed PostgreSQL instances, client access and backups.</p>
    </div>
    <div class="controls">
      <button class="secondary" disabled={loading || busy} on:click={refresh}>Refresh</button>
      <button class="primary" disabled={busy || discovering || $readOnly} on:click={toggleCreation}>
        {creating ? 'Cancel' : 'Create instance'}
      </button>
    </div>
  </header>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if $readOnly}<p class="muted">Creating or retiring an instance requires Proxmox write access.</p>{/if}

  {#if creating}
    <form class="panel" on:submit|preventDefault={create}>
      <h2>New PostgreSQL instance</h2>
      <p class="muted">Use a Debian 12 or 13 standard template. Hostable needs SSH and PostgreSQL access to this guest.</p>
      <div class="fields">
        <label>Name<input bind:value={name} required /></label>
        <label>Node
          <select value={node} disabled={discovering} on:change={e => discover(e.currentTarget.value)} required>
            {#each infra.nodes as n}<option>{n}</option>{/each}
          </select>
        </label>
        <label>OS template
          <select bind:value={template} disabled={discovering} required>
            {#each templates as t}<option value={t.volid}>{t.volid}</option>{/each}
          </select>
        </label>
        <label>Storage pool
          <select bind:value={storage} disabled={discovering} required>
            {#each infra.root as s}<option>{s}</option>{/each}
          </select>
        </label>
        <label>Data volume (GiB)<input type="number" min="1" bind:value={size} required /></label>
        <label>Bridge
          <select bind:value={bridge} disabled={discovering} required>
            {#each infra.bridges as b}<option>{b}</option>{/each}
          </select>
        </label>
        <label>Stable IP / CIDR<input bind:value={ip} required placeholder="192.168.1.30/24" /></label>
        <label>Gateway<input bind:value={gateway} placeholder="192.168.1.1" /></label>
      </div>
      {#if discovering}
        <p class="muted" role="status">Loading storage, bridges and templates…</p>
      {:else if !template && !error}
        <p class="warning">Download a supported Debian standard template on this node in Proxmox.</p>
      {/if}
      <label>Allowed application networks (CIDRs)<textarea bind:value={cidrs} required placeholder="192.168.1.0/24"></textarea></label>
      <div class="fields">
        <label>Backup interval in hours (0 disables)<input type="number" min="0" max="8760" bind:value={interval} required /></label>
        <label>Backups to retain<input type="number" min="1" max="100" bind:value={retention} required /></label>
      </div>
      <button class="primary" disabled={busy || !template || discovering || $readOnly}>Provision database</button>
    </form>
  {/if}
  {#if instances.length}
    <div class="cards">
      {#each instances as instance}
        <article class="panel">
          <div class="row"><h2>{instance.name}</h2><span class="badge">{instance.status}</span></div>
          <p><code>{instance.host}:{instance.port}</code> · LXC {instance.vmid || 'pending'} on {instance.node}</p>
          <p class="muted">{instance.data_size_gb} GiB on {instance.storage}</p>
          {#if instance.error}<p class="error">{instance.error}</p>{/if}
          <div class="controls">
            <button class="secondary" disabled={busy || discovering}
              on:click={() => { creating = false; void perform(() => select(instance)); }}>Manage</button>
            <button class="secondary" disabled={busy || !instance.task_id} on:click={() => monitor(instance.task_id)}>Provisioning job</button>
          </div>
        </article>
      {/each}
    </div>
  {:else if loading}
    <p class="muted" role="status">Loading databases…</p>
  {:else if !creating && !error}
    <div class="panel empty">
      <svg width="34" height="34" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
        <ellipse cx="12" cy="5" rx="8" ry="3"/><path d="M4 5v14c0 4 16 4 16 0V5M4 12c0 4 16 4 16 0"/>
      </svg>
      <h2>No managed databases yet</h2>
      <p class="muted">Each instance runs in its own LXC with persistent storage, TLS and separate application credentials.</p>
      <a href="#operations">Review backup and recovery settings</a>
    </div>
  {/if}

  {#if selected}
    <div class="panel">
      <div class="row">
        <h2>{selected.name}</h2>
        <span class:warning={!selected.connection_ready}>{selected.connection_ready ? 'SQL connection verified' : 'SQL connection unavailable'}</span>
      </div>
      <p class="muted">Data volume · {selected.data_volume || 'Pending'} · TLS · {selected.tls_mode}</p>
      {#if selected.tls_mode === 'managed_ca'}
        <button class="secondary" disabled={busy} on:click={() => perform(async () => {
          const r = await apiPost('/databases/' + selected.id + '/certificate/renew', {});
          monitor(r.task_id);
        })}>Renew database certificate</button>
      {/if}
      <h3>Application databases</h3>
      {#if apps.length}
        <div class="scroll">
          <table>
            <thead><tr><th>Database / user</th><th>Last backup</th><th>Actions</th></tr></thead>
            <tbody>
              {#each apps as app}
                {@const ready = selected.status === 'ready' && app.status === 'ready'}
                <tr>
                  <td>{app.name} / {app.username}{#if app.status}<p class="muted">{app.status}</p>{/if}</td>
                  <td>
                    {app.last_backup_at ? new Date(app.last_backup_at * 1000).toLocaleString() : 'None'}
                    {#if app.last_backup_error}<p class="error">{app.last_backup_error}</p>{/if}
                  </td>
                  <td>
                    <div class="controls">
                      <button class="secondary" disabled={busy} on:click={() => showBackups(app)}>Backups</button>
                      <button class="secondary" disabled={busy || !ready} on:click={() => reveal(app)}>Show credentials</button>
                      <button class="secondary" disabled={busy || !ready} on:click={() => backup(app)}>Back up</button>
                      <button class="secondary" disabled={busy || selected.status !== 'ready' || !['ready','revoked','rotating','rotation_interrupted'].includes(app.status)} on:click={() => rotate(app)}>Rotate password</button>
                      <button class="danger" disabled={busy || selected.status !== 'ready' || !['ready','revoked'].includes(app.status)} on:click={() => revoke(app)}>Revoke login</button>
                    </div>
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {:else}
        <p class="muted">There are no application databases on this instance.</p>
      {/if}

      {#if selected.status === 'ready'}
        <form on:submit|preventDefault={addApp}>
          <div class="fields">
            <label>New database<input bind:value={appName} pattern="[a-z][a-z0-9_]*" required /></label>
            <label>Dedicated username<input bind:value={username} pattern="[a-z][a-z0-9_]*" required /></label>
          </div>
          <button class="primary" disabled={busy}>Create application database</button>
        </form>
        <details>
          <summary>Access and scheduled backups</summary>
          <form on:submit|preventDefault={saveAccess}>
            <label>Allowed client CIDRs<textarea bind:value={cidrs} required></textarea></label>
            <div class="fields">
              <label>Backup interval in hours (0 disables)<input type="number" min="0" max="8760" bind:value={interval} required /></label>
              <label>Retention count<input type="number" min="1" max="100" bind:value={retention} required /></label>
            </div>
            <div class="controls">
              <button class="primary" disabled={busy}>Apply settings</button>
              <button type="button" class="danger" disabled={busy || $readOnly} on:click={retire}>Retire and preserve data</button>
            </div>
          </form>
        </details>
      {/if}
    </div>
  {/if}

  {#if activeApp}
    <div class="panel">
      {#if credentials}
        <div class="row">
          <h2>Connection · {activeApp.name}</h2>
          <button class="secondary" on:click={() => credentials = null}>Hide credentials</button>
        </div>
        <p class="muted">Configure your client with <code>sslmode=verify-full</code> and set <code>sslrootcert</code> to the trusted certificate.</p>
        <pre>{credentials.uri}</pre>
        <div class="fields">
          <label>Username<input readonly value={credentials.username} /></label>
          <label>Password<input readonly type="password" value={credentials.password} /></label>
        </div>
        <button class="secondary" on:click={downloadCertificate}>Download TLS certificate</button>
        <h3>Backups</h3>
      {:else}
        <h2>Backups · {activeApp.name}</h2>
      {/if}
      {#each backups as b}
        <div class="row backup">
          <div>
            {new Date(b.created_at*1000).toLocaleString()} · {Math.round(b.bytes/1024)} KiB · {b.encrypted ? 'Encrypted' : 'Unencrypted'}
            <p class="muted"><code>{b.id}</code></p>
          </div>
          <button class="secondary" on:click={() => { restoring = b; target = ''; restoreName = ''; restoreUser = ''; }}>Restore into new database</button>
        </div>
      {:else}
        <p class="muted">{busy ? 'Loading backups…' : 'No successful backups yet.'}</p>
      {/each}
    </div>
  {/if}
  {#if restoring}
    <form class="panel" on:submit|preventDefault={restore}>
      <h2>Restore into a new database</h2>
      <p class="muted">Existing data stays intact. Choose a separate instance to verify recovery.</p>
      <div class="fields">
        <label>Target instance
          <select bind:value={target} required>
            <option value="">Select an instance</option>
            {#each instances.filter(i => i.status === 'ready') as i}<option value={i.id}>{i.name}</option>{/each}
          </select>
        </label>
        <label>New database name<input required bind:value={restoreName} pattern="[a-z][a-z0-9_]*" /></label>
        <label>New username<input required bind:value={restoreUser} pattern="[a-z][a-z0-9_]*" /></label>
      </div>
      <div class="controls">
        <button class="primary" disabled={busy}>Restore backup</button>
        <button class="secondary" type="button" disabled={busy} on:click={() => restoring = null}>Cancel</button>
      </div>
    </form>
  {/if}
  {#if task}
    <div class="panel">
      <div class="row">
        <h2>Operation · {jobStatus}</h2>
        <a href={'#jobs/' + encodeURIComponent(task)}>{task}</a>
      </div>
      <pre>{events.map(e => '[' + e.step + '] ' + e.message).join('\n')}</pre>
    </div>
  {/if}
</section>

<style>
  .controls, .row { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; }
  .row { justify-content: space-between; }
  .panel { overflow-wrap: anywhere; }
  .panel p { margin: 8px 0; }
  .panel h3, details { margin: 20px 0 10px; }
  .fields, form > label { margin: 14px 0; }
  .backup, details { padding-top: 14px; border-top: 1px solid var(--line); }
  .backup { margin-top: 14px; }
  .backup p { margin-bottom: 0; }
  .warning { color: var(--warn); }
  .empty { padding-block: 36px; text-align: center; }
  .empty p { max-width: 50ch; margin: 8px auto 16px; }
  .empty svg { color: var(--accent); margin-bottom: 12px; }
</style>
