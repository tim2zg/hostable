<script lang="ts">
  import { onMount } from 'svelte';
  import { apiDelete, apiGet, apiPost } from './api';
  import { readOnly, refreshStats, statsError } from './access';
  import { toasts } from './toast';
  import Icon from './Icon.svelte';

  type Snapshot = { name: string; description?: string; snaptime?: number };
  export let vmid: number;
  export let busy: string;
  export let disabled: boolean;

  let snapshots: Snapshot[] = [];
  let loading = true;
  let error = '';
  let name = '';
  let description = '';
  const controller = new AbortController();
  $: canWrite = !$readOnly && !$statsError && !disabled;
  $: validName = /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/.test(name) && !name.includes('..') && name !== 'current';

  async function load() {
    if (controller.signal.aborted) return;
    loading = true;
    error = '';
    try {
      const result = await apiGet('/lxcs/' + vmid + '/snapshots', controller.signal);
      if (!Array.isArray(result?.data)) throw new Error('No snapshot list returned.');
      snapshots = (result.data as Snapshot[])
        .filter(snapshot => snapshot.name !== 'current')
        .sort((a, b) => (b.snaptime ?? 0) - (a.snaptime ?? 0));
    } catch (e) {
      if (!controller.signal.aborted) error = e instanceof Error ? e.message : 'Unable to load snapshots.';
    } finally {
      loading = false;
    }
  }

  async function change(action: 'create' | 'restore' | 'delete', snapshot: string) {
    if (!canWrite || busy || loading || error || !snapshot || snapshot === '.' || snapshot === '..' || (action === 'create' && !validName)) return;
    if (action === 'restore' && !confirm('Restore LXC ' + vmid + ' to “' + snapshot + '”? All changes since this snapshot will be lost.')) return;
    if (action === 'delete' && !confirm('Permanently delete snapshot “' + snapshot + '” from LXC ' + vmid + '?')) return;

    const base = '/lxcs/' + vmid + '/snapshots';
    const path = base + '/' + encodeURIComponent(snapshot);
    busy = { create: 'Creating snapshot…', restore: 'Restoring snapshot…', delete: 'Deleting snapshot…' }[action];
    try {
      if (action === 'create') {
        await apiPost(base, { snapname: snapshot, description });
        name = '';
        description = '';
      } else if (action === 'restore') {
        await apiPost(path + '/rollback', {});
      } else {
        await apiDelete(path);
      }
      const result = { create: 'created', restore: 'restored', delete: 'deleted' }[action];
      toasts.add('Snapshot “' + snapshot + '” ' + result + ' on LXC ' + vmid, 'success');
    } catch (e) {
      toasts.add(e instanceof Error ? e.message : 'Snapshot operation failed.', 'error', 6000);
    } finally {
      busy = '';
      if (action === 'restore') void refreshStats();
      void load();
    }
  }

  onMount(() => {
    void load();
    return () => controller.abort();
  });
</script>

<div class="snapshots">
  <header>
    <h2>Snapshots</h2>
    <button class="secondary" on:click={load} disabled={loading || !!busy}>
      <Icon name="refresh" size={14} /> Refresh
    </button>
  </header>
  {#if canWrite}
    <form on:submit|preventDefault={() => change('create', name)}>
      <label>Name
        <input required maxlength="64" placeholder="before-update" bind:value={name} disabled={!!busy} aria-invalid={!!name && !validName} />
      </label>
      <label>Description (optional)
        <input placeholder="What changed?" bind:value={description} disabled={!!busy} />
      </label>
      <button class="primary" disabled={!validName || !!busy || loading || !!error}>Create snapshot</button>
    </form>
    {#if name && !validName}
      <p role="alert">Start with a letter or number. Use letters, digits, underscores, hyphens or single dots. Proxmox reserves “current”.</p>
    {/if}
  {/if}
  {#if error}
    <p role="alert">{error}</p>
  {:else if loading}
    <p role="status">Loading snapshots…</p>
  {:else}
    {#each snapshots as snapshot (snapshot.name)}
      <div class="snapshot">
        <div>
          <strong>{snapshot.name}</strong>
          {#if snapshot.snaptime}
            <span class="muted">{new Date(snapshot.snaptime * 1000).toLocaleString()}</span>
          {/if}
          {#if snapshot.description}<p>{snapshot.description}</p>{/if}
        </div>
        {#if canWrite}
          <div class="controls">
            <button class="secondary" disabled={!!busy} on:click={() => change('restore', snapshot.name)}>Restore</button>
            <button class="secondary remove" disabled={!!busy} on:click={() => change('delete', snapshot.name)}>Delete</button>
          </div>
        {/if}
      </div>
    {:else}
      <p>No snapshots for this container.</p>
    {/each}
  {/if}
</div>

<style>
  .snapshots { padding: 20px; }
  header, .snapshot, .controls { display: flex; align-items: center; flex-wrap: wrap; justify-content: space-between; gap: 10px; }
  h2 { font-size: 16px; margin: 0; }
  form { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1.3fr) auto; align-items: end; gap: 12px; margin-top: 18px; }
  label { display: grid; gap: 6px; font-size: 13px; color: var(--muted); }
  input { width: 100%; min-width: 0; }
  .snapshot { border-top: 1px solid var(--line); padding-top: 16px; margin-top: 16px; overflow-wrap: anywhere; }
  .snapshot > div { min-width: 0; }
  .snapshot span { display: inline-block; font-size: 12px; margin-left: 6px; }
  p { color: var(--muted); margin: 16px 0 0; }
  .snapshot p { margin-top: 4px; white-space: pre-line; }
  p[role=alert], button.remove { color: var(--danger); }
  @media (max-width: 850px) { form { grid-template-columns: 1fr; } }
</style>
