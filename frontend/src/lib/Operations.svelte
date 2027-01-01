<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import { apiGet, apiPost, apiPut } from './api';
  import { watchJob, type TaskEvent } from './jobs';

  let health: any[] = [], recovery: any = null, instances: any[] = [];
  let error = '', busy = false, saved = false;
  let target = '', interval = 0, maxBackupAge = 24, maxDrillAge = 168, targetRestore = 3600;
  let backupId = '', drillTarget = '', task = '', status = '';
  let events: TaskEvent[] = [];
  let stopWatch: (() => void) | undefined;

  const date = (seconds: number | null) => seconds ? new Date(seconds * 1000).toLocaleString() : 'None recorded';
  function duration(seconds: number | null) {
    if (seconds == null) return 'Not measured';
    if (seconds < 60) return seconds + 's';
    if (seconds < 3600) return Math.floor(seconds / 60) + 'm ' + seconds % 60 + 's';
    return Math.floor(seconds / 3600) + 'h ' + Math.floor(seconds % 3600 / 60) + 'm';
  }

  $: reports = health.filter(report => report.kind !== 'recovery');
  $: ready = instances.filter(instance => instance.status === 'ready');
  $: verifying = status === 'running' || status === 'queued';

  async function action(fn: () => Promise<void>) {
    busy = true;
    saved = false;
    error = '';
    try { await fn(); }
    catch (e: any) { error = e.message; }
    finally { busy = false; }
  }

  async function load() {
    [health, recovery, instances] = await Promise.all([apiGet('/monitoring'), apiGet('/recovery'), apiGet('/databases')]);
    const policy = recovery.policy;
    target = policy.target_instance_id || '';
    drillTarget = target;
    interval = policy.interval_hours;
    maxBackupAge = policy.max_backup_age_hours;
    maxDrillAge = policy.max_drill_age_hours;
    targetRestore = policy.target_restore_seconds;
  }

  function collect() {
    return action(async () => {
      health = await apiPost('/monitoring/refresh', {});
      recovery = await apiGet('/recovery');
    });
  }

  function save() {
    return action(async () => {
      await apiPut('/recovery/policy', {
        target_instance_id: target || null,
        interval_hours: interval,
        max_backup_age_hours: maxBackupAge,
        max_drill_age_hours: maxDrillAge,
        target_restore_seconds: targetRestore
      });
      await load();
      saved = true;
    });
  }

  function verify() {
    if (verifying || busy) return;
    return action(async () => {
      const result = await apiPost('/databases/backups/' + encodeURIComponent(backupId.trim()) + '/verify', {
        target_instance_id: drillTarget
      });
      task = result.task_id;
      stopWatch?.();
      status = 'queued';
      events = [];
      stopWatch = watchJob(task, (ev, state) => {
        events = ev;
        status = state;
        if (['succeeded', 'failed', 'interrupted', 'cancelled'].includes(state)) {
          stopWatch?.();
          void apiGet('/recovery').then(report => recovery = report).catch(e => error = e.message);
        }
      });
    });
  }

  onMount(() => void action(load));
  onDestroy(() => stopWatch?.());
</script>

<section class="platform">
  <header class="page-head">
    <div>
      <h1>Health and recovery</h1>
      <p class="muted">Inspect managed services, backup age and verified restore times.</p>
    </div>
    <div class="controls">
      <button class="secondary" disabled={busy} on:click={() => action(load)}>Refresh reports</button>
      <button class="primary" disabled={busy} on:click={collect}>Check live health</button>
    </div>
  </header>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if !recovery && busy}<p class="muted" role="status">Loading reports…</p>{/if}

  {#if recovery}
    {@const notices = recovery.notifications}
    {#if reports.length}
      <div class="cards">
        {#each reports as r}
          <article class="panel">
            <div class="row">
              <h2>{#if r.kind === 'container' && r.vmid}<a href={'#lxc/' + r.vmid}>{r.name}</a>{:else}{r.name}{/if}</h2>
              <span class="badge" class:warning={r.alerts?.length}>{r.status}</span>
            </div>
            <p class="muted">{r.kind} · {date(r.observed_at)}</p>
            {#if r.application_health}<p>{r.application_health}</p>{/if}
            {#if r.connections}<p>{r.connections.used} of {r.connections.max} connections</p>{/if}
            {#each r.backups || [] as b}<p>{b.name} · Last backup {date(b.last_backup_at)}</p>{/each}
            {#each r.alerts || [] as a}<p class="error">{a}</p>{/each}
            {#if r.filesystem_usage}<details><summary>Mounted filesystem capacity</summary><pre>{r.filesystem_usage}</pre></details>{/if}
            {#if r.metrics}<details><summary>Resource metrics</summary><pre>{JSON.stringify(r.metrics, null, 2)}</pre></details>{/if}
          </article>
        {/each}
      </div>
    {:else}
      <div class="panel">
        <h2>No service reports yet</h2>
        <p class="muted">Run a live check for applications and databases managed by Hostable. See <a href="#lxc">all guests</a> for Proxmox resource usage.</p>
      </div>
    {/if}

    <div class="panel">
      <div class="row"><h2>Backup coverage</h2><a href="#databases">Manage databases</a></div>
      {#if recovery.objectives?.length}
        <div class="scroll">
          <table>
            <thead>
              <tr><th>Application</th><th>Backup age</th><th>Last verified restore</th><th>Restore time</th><th>Status</th></tr>
            </thead>
            <tbody>
              {#each recovery.objectives as r}
                <tr>
                  <td>{r.name}</td><td>{duration(r.backup_age_seconds)}</td>
                  <td>{date(r.last_verified_at)}</td><td>{duration(r.restore_duration_seconds)}</td>
                  <td>
                    {#if r.alerts.length}
                      <details><summary class="warning">Needs attention</summary>
                        {#each r.alerts as warning}<p class="error">{warning}</p>{/each}
                      </details>
                    {:else}<span class="good">Within targets</span>{/if}
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {:else}
        <p class="muted">Coverage appears here when an application database is ready.</p>
      {/if}
      <details class="targets">
        <summary>Recovery targets and schedule</summary>
        <form on:submit|preventDefault={save} on:input={() => saved = false}>
          <div class="fields">
            <label>Maximum backup age (hours)<input type="number" min="0" max="8760" required bind:value={maxBackupAge}/></label>
            <label>Maximum restore drill age (hours)<input type="number" min="0" max="8760" required bind:value={maxDrillAge}/></label>
            <label>Target restore time (seconds)<input type="number" min="0" max="86400" required bind:value={targetRestore}/></label>
          </div>
          <div class="fields">
            <label>Verification instance
              <select bind:value={target} required={interval > 0}>
                <option value="">Choose a separate instance</option>
                {#each ready as i}<option value={i.id}>{i.name}</option>{/each}
              </select>
            </label>
            <label>Restore drill interval (hours)<input type="number" min="0" max="8760" required bind:value={interval}/></label>
          </div>
          <p class="muted">Set any target or interval to zero to disable it. Restore time covers the restore, verification and cleanup. Schedule backups on each database separately.</p>
          <div class="controls">
            <button class="primary" disabled={busy}>Save targets and drill schedule</button>
            {#if saved}<span class="good" role="status">Schedule saved</span>{/if}
          </div>
        </form>
      </details>
    </div>

    <div class="cards">
      <div class="panel">
        <h2>Backup storage</h2>
        <p><code>{recovery.backup_directory}</code></p>
        <p class="muted">{recovery.encrypted_backups ? 'GPG encryption configured' : 'Encryption off'}</p>
        {#if !recovery.independent_destination_configured}
          <p class="warning">Mount a separate backup destination to protect against manager disk failure.</p>
        {:else}
          <p class="muted">Test whether you can recover this storage if the manager disk fails.</p>
        {/if}
      </div>
      <div class="panel">
        <h2>Alert delivery</h2>
        <p class:warning={notices.active_alerts > 0}>{notices.active_alerts} active warnings · {notices.pending_transitions} pending notifications</p>
        {#if notices.configured}
          <p class="muted">Last HTTPS delivery · {date(notices.last_success_at)}</p>
        {:else}
          <p class="muted">Set a webhook URL and optional bearer token on the manager to receive warnings and recovery notices.</p>
        {/if}
        {#if notices.error}<p class="error">{notices.error}</p><p>Next retry · {date(notices.next_attempt_at)}</p>{/if}
      </div>
    </div>

    <div class="panel">
      <h2>Verify a backup</h2>
      <p class="muted">Restore a copy to a separate instance, check row counts and remove the verification copy.</p>
      {#if ready.length}
        <form class="verify" on:submit|preventDefault={verify}>
          <label>Backup ID<input required bind:value={backupId} placeholder="backup_…"/></label>
          <label>Verification instance
            <select bind:value={drillTarget} required>
              <option value="">Choose a separate instance</option>
              {#each ready as i}<option value={i.id}>{i.name}</option>{/each}
            </select>
          </label>
          <button class="secondary" disabled={busy || verifying || !drillTarget || !backupId.trim()}>Verify this backup now</button>
        </form>
      {:else}<p class="muted">A ready verification instance is required.</p>{/if}
      {#if task}
        <div class="row"><strong>Verification · {status}</strong><a href={'#jobs/'+encodeURIComponent(task)}>Open operation details</a></div>
        <pre>{events.map(e=>'['+e.step+'] '+e.message).join('\n')}</pre>
      {/if}
      {#if recovery.verification.length}
        <h3>Restore drill results</h3>
        {#each recovery.verification as v}
          <p><code>{v.backup_id}</code> · {v.status} · {date(v.finished_at)} · {duration(v.duration_seconds)}</p>
          {#if v.error}<p class="error">{v.error}</p>{/if}
        {/each}
      {/if}
      <details>
        <summary>Retained verification targets</summary>
        <pre>{JSON.stringify(recovery.retained_targets, null, 2)}</pre>
      </details>
      <p class="muted">{recovery.pitr}</p>
    </div>
  {/if}
</section>

<style>
  .row, .controls, .verify { display: flex; flex-wrap: wrap; gap: 10px; align-items: center; }
  .row { justify-content: space-between; }
  .verify { align-items: end; margin: 14px 0; }
  .verify label { flex: 1 1 200px; min-width: 0; }
  .panel { overflow-wrap: anywhere; }
  .panel p { margin: 8px 0 0; }
  .panel details, .fields, .panel .controls, .scroll { margin-top: 14px; }
  .targets { border-top: 1px solid var(--line); padding-top: 14px; }
  td details { margin-top: 0; }
  .warning { color: var(--warn); }
  .good { color: var(--accent); }
</style>
