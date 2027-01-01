<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { apiGet, apiPost } from './api';
  import { readOnly } from './access';
  import type { Job } from './jobs';

  const pageSize = 50;
  const states = ['queued', 'running', 'succeeded', 'failed', 'interrupted', 'cancelled'];
  const active = (job: Job) => ['queued', 'running'].includes(job.status);
  const endpoint = (id: string) => '/jobs/' + encodeURIComponent(id);
  const labels: Record<string, string> = {
    rollback: 'Recover previous container',
    resume: 'Resume deployment',
    confirm_complete: 'Confirm completed update'
  };
  let jobs: Job[] = [];
  let selected: Job | null = null;
  let inspection: {job: Job, actions: string[]} | null = null;
  let offset = 0;
  let filter = '';
  let pageError = '', detailError = '', actionError = '';
  let busy = false, fetching = false, hasNext = false, initialized = false;
  let listRequest: AbortController | undefined;
  let detailsRequest: AbortController | undefined;
  let timer: ReturnType<typeof setTimeout>;
  let mounted = false;
  let selection = '';
  let detailsPanel: HTMLDivElement | undefined;

  async function details(id: string) {
    detailsRequest?.abort();
    if (!id) return;
    const controller = new AbortController();
    detailsRequest = controller;
    try {
      const result = await apiGet(endpoint(id), controller.signal);
      if (controller.signal.aborted) return;
      selected = result;
      if (active(result) && !fetching) schedule();
      detailError = '';
    } catch (e: any) {
      if (!controller.signal.aborted) detailError = e.message;
    }
  }

  function route() {
    const [view, id] = window.location.hash.slice(1).split('/');
    if (view !== 'jobs') return;
    selected = null;
    inspection = null;
    actionError = detailError = selection = '';
    detailsRequest?.abort();
    if (!id) return;
    try {
      selection = decodeURIComponent(id);
      void tick().then(() => detailsPanel?.focus());
      void details(selection);
    } catch {
      detailError = 'Invalid operation link.';
    }
  }

  function schedule() {
    clearTimeout(timer);
    if (document.hidden || !mounted) return;
    const interval = (selected && active(selected)) || jobs.some(active) ? 5000 : 30000;
    timer = setTimeout(() => void refresh(false), interval);
  }

  async function refresh(manual = true) {
    if (!mounted) return;
    clearTimeout(timer);
    listRequest?.abort();
    const controller = new AbortController();
    listRequest = controller;
    fetching = true;
    const query = new URLSearchParams({limit: String(pageSize + 1), offset: String(offset)});
    if (filter) query.set('status', filter);
    if (selection && (manual || !selected || active(selected))) void details(selection);
    try {
      const page: Job[] = await apiGet('/jobs?' + query, controller.signal);
      if (controller.signal.aborted) return;
      hasNext = page.length > pageSize;
      jobs = page.slice(0, pageSize);
      pageError = '';
    } catch (e: any) {
      if (!controller.signal.aborted) pageError = e.message;
    } finally {
      if (!controller.signal.aborted) {
        fetching = false;
        initialized = true;
        schedule();
      }
    }
  }

  async function act(action: string) {
    if (!selected || busy) return;
    const id = selected.id;
    busy = true;
    actionError = '';
    try {
      if (action === 'inspect') {
        const result = await apiPost(endpoint(id) + '/inspect', {});
        if (selection === id) inspection = result;
      } else {
        if (action === 'cancel') await apiPost(endpoint(id) + '/cancel', {});
        else await apiPost(endpoint(id) + '/recover', {action});
        if (selection === id) inspection = null;
      }
      await refresh();
    } catch (e: any) {
      if (selection === id) actionError = e.message;
    } finally {
      busy = false;
    }
  }

  function page(next: number) {
    offset = Math.max(0, next);
    jobs = [];
    initialized = false;
    void refresh();
  }

  onMount(() => {
    mounted = true;
    function visibility() {
      clearTimeout(timer);
      if (!document.hidden) void refresh(false);
    }
    void refresh();
    route();
    window.addEventListener('hashchange', route);
    document.addEventListener('visibilitychange', visibility);
    return () => {
      mounted = false;
      clearTimeout(timer);
      listRequest?.abort();
      detailsRequest?.abort();
      window.removeEventListener('hashchange', route);
      document.removeEventListener('visibilitychange', visibility);
    };
  });
</script>

<section class="platform">
  <header class="page-head">
    <div>
      <h1>Operation history</h1>
      <p class="muted">Follow progress, inspect resources and recover interrupted deployments.</p>
    </div>
    <div class="controls">
      <select aria-label="Status" value={filter} on:change={event => {filter = event.currentTarget.value; page(0);}}>
        <option value="">All statuses</option>
        {#each states as s}<option value={s}>{s[0].toUpperCase() + s.slice(1)}</option>{/each}
      </select>
      <button class="secondary" disabled={fetching} on:click={() => refresh()}>Refresh</button>
    </div>
  </header>
  {#if pageError}<p class="error" role="alert">{pageError}</p>{/if}

  {#if selection || detailError}
    <div class="panel detail" bind:this={detailsPanel} tabindex="-1" role="region" aria-label="Operation details">
      <div class="row">
        <h2>{selected?.resource || 'Operation details'}</h2>
        <a href="#jobs">Close details</a>
      </div>
      {#if detailError}<p class="error" role="alert">{detailError}</p>{/if}
      {#if selected}
        <p class="controls">
          <span class="state" data-status={selected.status}>{selected.status}</span>
          <a href={'#jobs/'+encodeURIComponent(selected.id)}>{selected.id}</a>
        </p>
        {#if selected.events.length}
          <pre>{selected.events.map(e=>'['+e.step+'] '+e.message).join('\n')}</pre>
        {:else}<p class="muted">No events recorded yet.</p>{/if}
        <div class="controls">
          <button class="secondary" disabled={busy} on:click={() => act('inspect')}>Inspect live resources</button>
          {#if selected.cancellable && active(selected)}
            <button class="danger" disabled={busy || selected.cancel_requested} on:click={() => act('cancel')}>
              {selected.cancel_requested ? 'Cancellation requested' : 'Request cancellation'}
            </button>
          {/if}
        </div>
        {#if actionError}<p class="error" role="alert">{actionError}</p>{/if}
        {#if inspection && inspection.job.id === selected.id}
          <pre>{JSON.stringify(inspection, null, 2)}</pre>
          <div class="controls">
            {#each inspection.actions as action}
              <button class="primary" disabled={busy || ($readOnly && action !== 'confirm_complete')} on:click={() => act(action)}>
                {labels[action] || action}
              </button>
            {/each}
          </div>
          {#if $readOnly && inspection.actions.some(action => action !== 'confirm_complete')}
            <p class="muted">Recovering a container requires Proxmox write access.</p>
          {/if}
        {/if}
      {:else if !detailError}<p class="muted">Loading operation…</p>{/if}
    </div>
  {/if}

  <div class="panel scroll">
    {#if jobs.length}
      <table>
        <thead><tr><th>Operation</th><th>Resource</th><th>Status</th><th>Created</th><th aria-label="Details"></th></tr></thead>
        <tbody>
          {#each jobs as job (job.id)}
            <tr class:current={job.id === selection}>
              <td>{job.kind}</td><td>{job.resource}</td>
              <td><span class="state" data-status={job.status}>{job.status}</span></td>
              <td class="muted">{new Date(job.created_at * 1000).toLocaleString()}</td>
              <td><a href={'#jobs/' + encodeURIComponent(job.id)} aria-label={'Details for ' + job.resource}>Details</a></td>
            </tr>
          {/each}
        </tbody>
      </table>
    {:else if !initialized}
      <p class="muted" role="status">Loading operations…</p>
    {:else if !pageError}
      <div class="empty">
        <h2>{filter || offset ? 'No matching operations' : 'No operations yet'}</h2>
        <p class="muted">
          {filter || offset ? 'Choose another status or page.' : 'Deployments, updates and backup tasks will appear here.'}
        </p>
      </div>
    {/if}
  </div>
  <footer class="row">
    <span class="muted">Failed, cancelled and interrupted operations are retained for inspection.</span>
    {#if hasNext || offset}
      <div class="controls">
        <button class="secondary" disabled={!offset || fetching} on:click={() => page(offset - pageSize)}>Previous</button>
        <span class="muted">Page {offset / pageSize + 1}</span>
        <button class="secondary" disabled={!hasNext || fetching} on:click={() => page(offset + pageSize)}>Next</button>
      </div>
    {/if}
  </footer>
</section>

<style>
  .row, .controls { display: flex; align-items: center; flex-wrap: wrap; gap: 10px; }
  .row { justify-content: space-between; }
  .controls select { width: auto; }
  .current { background: var(--raised); }
  .detail { overflow-wrap: anywhere; scroll-margin-top: 24px; }
  .detail .controls, footer { margin-top: 12px; }
  .empty { text-align: center; padding: 32px 0; }
  .empty p { margin: 5px 0 0; }
  .state { display: inline-flex; align-items: center; gap: 6px; text-transform: capitalize; color: var(--muted); }
  .state::before { content: ''; width: 6px; height: 6px; background: currentColor; border-radius: 50%; }
  .state[data-status="succeeded"] { color: var(--accent); }
  .state[data-status="failed"] { color: var(--danger); }
  .state[data-status="running"], .state[data-status="interrupted"] { color: var(--warn); }
  footer { font-size: 13px; }
</style>
