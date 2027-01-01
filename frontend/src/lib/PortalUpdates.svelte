<script lang="ts">
  import { onMount } from 'svelte';
  import { apiGet, apiPost, apiPut } from './api';
  import Icon from './Icon.svelte';

  type Manager = {
    current_version: string; commit?: string; checked_at: number;
    policy: { automatic: boolean; check_interval_hours: number };
    latest?: { version: string; url: string }; update_available: boolean;
    can_install: boolean; unavailable_reason?: string; maintenance: boolean;
    operation?: { version: string; phase: string; message: string };
    error?: string;
  };
  let status: Manager | undefined;
  let automatic = false, interval = 6;
  let action = '', error = '', notice = '', waiting = false;
  let review = '';
  let loading = false;
  const controller = new AbortController();
  $: phase = status?.operation?.phase;
  $: tracking = waiting || (phase !== 'interrupted' && (status?.maintenance || phase === 'queued' || phase === 'applying'));
  $: blocked = loading || !!action || !!tracking || phase === 'interrupted';
  $: policyChanged = automatic !== status?.policy?.automatic || interval !== status?.policy?.check_interval_hours;

  function setStatus(result: Manager, reset = false) {
    if (!result?.current_version || !result?.policy) throw new Error('Manager update status is unavailable.');
    if (reset || !status) {
      automatic = result.policy.automatic;
      interval = result.policy.check_interval_hours;
    }
    if (result.latest?.version !== review || !result.update_available || result.maintenance) review = '';
    status = result;
    waiting = false;
  }
  async function refresh() {
    if (loading || action) return;
    loading = true;
    try {
      setStatus(await apiGet('/manager/updates', controller.signal));
      error = '';
    } catch (e: any) {
      error = tracking ? 'Waiting for Hostable to restart. This view reconnects automatically.' : e.message;
    } finally { loading = false; }
  }
  async function run(kind: 'save' | 'check' | 'install') {
    if (!status || blocked) return;
    action = kind;
    notice = error = '';
    try {
      if (kind === 'check') {
        review = '';
        setStatus(await apiPost('/manager/updates/check', {}));
      } else if (kind === 'save') {
        setStatus(await apiPut('/manager/updates/policy', { automatic, check_interval_hours: interval }), true);
        notice = 'Update policy saved.';
      } else if (review && review === status.latest?.version && status.can_install && status.update_available) {
        await apiPost('/manager/updates/install', { version: review });
        review = '';
        waiting = true;
      }
    } catch (e: any) {
      error = e.message;
      review = '';
    } finally { action = ''; }
    if (waiting && !controller.signal.aborted) await refresh();
  }
  onMount(() => {
    void refresh();
    const timer = window.setInterval(() => {
      if (tracking && !document.hidden) void refresh();
    }, 5000);
    return () => { clearInterval(timer); controller.abort(); };
  });
</script>

<section class="panel manager" aria-labelledby="manager-heading">
  <header>
    <Icon name="updates" size={19} />
    <h2 id="manager-heading">Hostable</h2>
    {#if status}
      <span class="status" class:ready={status.update_available || !!status.latest && !status.error}>
        {#if phase === 'interrupted'}Recovery required
        {:else if tracking}Updating…
        {:else if status.error}Check failed
        {:else if status.update_available}Update available
        {:else if status.latest}Up to date
        {:else}Not checked yet{/if}
      </span>
    {/if}
  </header>
  {#if error}
    <p role="alert" class="error">{error}</p>
    <button class="secondary" disabled={loading || !!action} on:click={refresh}>Refresh status</button>
  {/if}
  {#if status}
    <dl>
      <div>
        <dt>Installed</dt>
        <dd>{status.current_version}</dd>
      </div>
      <div>
        <dt>Latest release</dt>
        <dd>
          {#if status.latest}
            <a href={status.latest.url} target="_blank" rel="noreferrer">{status.latest.version} <Icon name="external" size={13} /></a>
          {:else}—{/if}
        </dd>
      </div>
      <div>
        <dt>Last checked</dt>
        <dd>{status.checked_at ? new Date(status.checked_at * 1000).toLocaleString() : 'Never'}</dd>
      </div>
    </dl>
    {#if status.error}<p class="error" role="alert">{status.error}</p>{/if}
    {#if status.operation}
      <p role="status"><strong>{status.operation.version} · {phase}</strong> {status.operation.message}</p>
      {#if phase === 'interrupted'}<p class="error">Inspect the retained staging directory and service logs before recovery.</p>{/if}
    {/if}
    {#if notice}<p role="status" class="success">{notice}</p>{/if}
    {#if review}
      <div class="review">
        <strong>Install Hostable {review}?</strong>
        <p>Hostable restarts briefly. The updater retains the previous binary, metadata and configuration for rollback if the readiness check fails.</p>
        <div class="actions">
          <button class="primary" disabled={blocked} on:click={() => run('install')}>{action === 'install' ? 'Verifying…' : 'Install ' + review}</button>
          <button class="secondary" disabled={blocked} on:click={() => review = ''}>Cancel</button>
        </div>
      </div>
    {:else}
      <div class="actions">
        <button class="secondary" disabled={blocked} on:click={() => run('check')}>
          <Icon name="refresh" size={14} /> {action === 'check' ? 'Checking…' : 'Check for updates'}
        </button>
        {#if status.can_install && status.update_available && status.latest}
          <button class="primary" disabled={blocked} on:click={() => review = status?.latest?.version || ''}>Review update</button>
        {/if}
      </div>
    {/if}
    {#if status.can_install}
      <details>
        <summary>Update policy · {status.policy.automatic ? 'Automatic installation' : 'Manual installation'}</summary>
        <form on:submit|preventDefault={() => run('save')}>
          <label for="manager-update-interval">Check interval in hours</label>
          <input id="manager-update-interval" type="number" min="1" max="168" required bind:value={interval} disabled={blocked}/>
          <label><input type="checkbox" disabled={blocked} bind:checked={automatic}/> Automatically install stable Hostable releases</label>
          <p>Hostable waits for active operations to finish, backs up its metadata and configuration, then restarts. A failed readiness check restores the previous installation.</p>
          <button class="primary" disabled={blocked || !policyChanged}>Save update policy</button>
        </form>
      </details>
    {:else}
      <details>
        <summary>Manual installation required</summary>
        <p>{status.unavailable_reason || 'This manager has self-updates disabled.'}</p>
      </details>
    {/if}
  {:else if !error}
    <p role="status">Reading installed version…</p>
  {/if}
</section>

<style>
  .manager { margin: 0; padding: 20px 22px; min-width: 0; overflow-wrap: anywhere; }
  header, .actions, label, a { display: flex; align-items: center; flex-wrap: wrap; gap: 10px; }
  h2 { margin: 0; font-size: 17px; font-weight: 600; letter-spacing: -.02em; }
  .status { color: var(--muted); font-size: 12px; margin-left: auto; }
  .ready, .success { color: var(--accent); }
  dl { display: flex; gap: 18px 36px; flex-wrap: wrap; margin: 20px 0; }
  dt, summary, p { font-size: 13px; color: var(--muted); }
  dd { margin: 5px 0 0; font-variant-numeric: tabular-nums; font-weight: 500; }
  a { gap: 5px; }
  p { line-height: 1.55; margin: 9px 0 14px; }
  .error { color: var(--danger); }
  .review { background: var(--raised); border-radius: 8px; padding: 16px; }
  details { margin-top: 18px; padding-top: 15px; border-top: 1px solid var(--line); }
  summary { cursor: pointer; }
  summary:hover { color: var(--text); }
  form { margin-top: 14px; }
  label { font-size: 13px; }
  input[type=number] { max-width: 130px; margin: 7px 0 13px; }
  input[type=checkbox] { width: 16px; height: 16px; margin: 0; accent-color: var(--accent); }
  @media(max-width: 600px) { .manager { padding: 17px; } }
</style>
