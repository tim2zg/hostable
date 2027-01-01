<script lang="ts">
  import {onMount} from 'svelte';
  import {apiGet, apiPost} from './api';
  import {refreshStats} from './access';
  import Icon from './Icon.svelte';

  const phases = {ready:'Ready', blocked:'Blocked', starting:'Start submitted', running:'Running · unverified', verified:'Gateway verified'};
  type Guest = {vmid:number; name:string; status:string};
  type App = {
    configured:true; source:Guest; target:Guest; version:string; origin:string;
    phase:keyof typeof phases; can_install:boolean; message:string;
  };
  const controller = new AbortController();
  let app:App | null = null;
  let loading = false, installing = false, submitted = false, timedOut = false;
  let error = '', timer:number | undefined;
  $: ready = app?.phase === 'ready' && !submitted && !error;
  $: verified = app?.phase === 'verified' && !error;

  function poll(deadline:number) {
    timedOut = Date.now() >= deadline;
    if (!timedOut && !controller.signal.aborted)
      timer = window.setTimeout(() => refresh(deadline), 4000);
  }

  async function refresh(deadline = Date.now() + 120000) {
    if (loading || installing) return;
    window.clearTimeout(timer);
    loading = true;
    timedOut = false;
    try {
      const status = await apiGet('/secureweb/app', controller.signal);
      if (controller.signal.aborted) return;
      app = status?.configured ? status : null;
      error = '';
      if (app?.phase !== 'ready') submitted = false;
      if (submitted || app?.phase === 'starting' || app?.phase === 'running') poll(deadline);
    } catch (e:any) {
      error = e.message;
    } finally {
      loading = false;
    }
  }

  async function install() {
    if (!app?.can_install || !ready || installing || loading) return;
    installing = true;
    try {
      const result = await apiPost('/secureweb/app/install', {
        vmid:app.target.vmid, source_vmid:app.source.vmid, version:app.version
      });
      if (result?.status !== 'submitted' || result.vmid !== app.target.vmid)
        throw new Error('Unexpected response. Refresh the container status before trying again.');
      if (controller.signal.aborted) return;
      submitted = true;
      poll(Date.now() + 120000);
      void refreshStats();
    } catch (e:any) {
      error = e.message;
    } finally {
      installing = false;
    }
  }

  onMount(() => {
    void refresh();
    return () => {
      controller.abort();
      window.clearTimeout(timer);
    };
  });
</script>

<article class="panel" aria-label="SecureWeb app">
  <header>
    <Icon name="shield" size={19} /><span class="eyebrow">Alpine · Native app</span>
    <button class="secondary" aria-label="Refresh SecureWeb status" disabled={loading || installing} on:click={() => refresh()}>
      <Icon name="refresh" size={14} />
    </button>
  </header>
  <div class="title">
    <h2>SecureWeb</h2>
    {#if app}<code>{app.version}</code>{/if}
    <span class:verified role="status">
      {error ? 'Status unavailable' : submitted ? phases.starting : app ? phases[app.phase] : loading ? 'Checking…' : 'Setup required'}
    </span>
  </div>
  {#if error}
    <p class="error" role="alert">{error}</p>
  {:else if app}
    <p>
      <a href={'#lxc/'+app.target.vmid}>CT {app.target.vmid} · {app.target.name}</a>
      <span class="muted"> · {app.target.status}</span>
    </p>
    {#if ready}
      <p>Start the staged gateway and relay with the restored database. Later starts reuse the saved data.</p>
      <p class="warning">The tunnel can bring public routes online. Keep {app.source.name} (CT {app.source.vmid}) stopped.</p>
      {#if app.can_install}
        <button class="primary" disabled={installing || loading} on:click={install}>{installing ? 'Submitting…' : 'Install SecureWeb'}</button>
      {:else}
        <p class="muted">{app.message || 'Read-only access. Starting this container requires power permission.'}</p>
      {/if}
    {:else}
      <p class="muted">{submitted ? 'Waiting for Proxmox to start the container.' : app.message}</p>
      {#if timedOut}
        <p class="warning">Verification timed out. Refresh to check the latest status.</p>
      {/if}
      {#if verified && /^https?:\/\//.test(app.origin)}
        <a class="secondary" href={app.origin} target="_blank" rel="noreferrer">Open gateway <Icon name="external" size={14}/></a>
      {/if}
    {/if}
  {:else if !loading}
    <p class="muted">Stage the Alpine container with the gateway, relay, database backup and private tunnel credentials to enable installation.</p>
  {/if}
</article>

<style>
  article { display:flex; flex-direction:column; gap:10px; overflow-wrap:anywhere; font-size:13px; line-height:1.55; }
  header, .title { display:flex; align-items:center; gap:9px; flex-wrap:wrap; }
  header, .verified { color:var(--accent); }
  header button { margin-left:auto; padding:7px; }
  h2 { font-size:18px; }
  code { color:var(--muted); }
  [role=status] { font-size:12px; border:1px solid var(--line); border-radius:5px; padding:2px 6px; }
  .warning { color:var(--warn); }
  article > :is(button,a) { margin-top:auto; align-self:flex-start; }
</style>
