<script lang="ts">
  import { onDestroy, tick } from 'svelte';
  import { apiPost, ApiError } from './api';
  import { stats, statsError, lastUpdate, readOnly, refreshStats, refreshing, type Guest } from './access';
  import { toasts } from './toast';
  import Icon from './Icon.svelte';

  export let guest: Guest;
  export let disabled: boolean;

  // Keep a copy of the reviewed target. Inventory polling must never retarget a confirmation.
  let reviewed: Guest | null = null;
  let dialog: HTMLDialogElement;
  let pending = false;
  let typedID = '';
  let disposed = false;
  let stale = true;
  let timer: number;
  const maxAge = 30000;
  function expire(updated: number) {
    window.clearTimeout(timer);
    const remaining = updated + maxAge - Date.now();
    stale = remaining <= 0;
    if (!stale) timer = window.setTimeout(() => stale = true, remaining);
  }
  $: expire($lastUpdate);
  onDestroy(() => { disposed = true; window.clearTimeout(timer); });

  function matches(target: Guest, current?: Guest) {
    return current?.canPower === true && !current.template &&
      current.vmid === target.vmid && current.type === target.type && current.name === target.name &&
      current.node === target.node && current.status === target.status &&
      (target.status === 'running' || target.status === 'stopped');
  }
  function allowed(target: Guest) {
    return !disposed && !document.hidden && $readOnly && !$statsError && !$refreshing && !disabled &&
      Date.now() - $lastUpdate < maxAge && location.hash === '#lxc/' + target.vmid &&
      matches(target, $stats?.guests.find(g => g.vmid === target.vmid));
  }
  $: changed = reviewed && !matches(reviewed, guest);
  $: unavailable = !!$statsError || $refreshing || stale || disabled || pending || !$readOnly;
  async function review() {
    if (pending || !allowed(guest)) return;
    typedID = '';
    reviewed = { ...guest };
    await tick();
    if (!disposed && !dialog.open) dialog.showModal();
  }
  async function apply() {
    const target = reviewed;
    if (!target || pending || !allowed(target)) return;
    const action = target.status === 'running' ? 'shutdown' : 'start';
    if (action === 'shutdown' && typedID !== String(target.vmid)) return;
    const confirmation = action === 'shutdown' ? Number(typedID) : target.vmid;
    dialog.close();
    pending = true;
    try {
      await refreshStats();
      if (!allowed(target)) {
        toasts.add('Power action canceled. Review the current guest and its access before trying again.', 'error', 6000);
        return;
      }
      const { vmid, name, node, type } = target;
      const result = await apiPost('/guests/' + vmid + '/power', { action, name, node, type, confirmation });
      if (result?.status === 'submitted') {
        toasts.add((action === 'start' ? 'Start' : 'Shutdown') + ' submitted. Check Proxmox for completion.', 'info', 8000);
      } else if (result?.status === 'ok') {
        toasts.add(name + ' (' + vmid + ') ' + (action === 'start' ? 'started.' : 'shut down.'), 'success');
      } else {
        toasts.add('Could not confirm completion. Check the guest in Proxmox before retrying.', 'warn', 8000);
      }
      await refreshStats();
    } catch (e) {
      toasts.add(e instanceof ApiError ? e.message : 'Connection lost. Check the guest state in Proxmox before retrying.', 'error', 7000);
      await refreshStats();
    } finally {
      pending = false;
    }
  }
</script>

{#if pending}
  <span class="muted" role="status">Waiting for Proxmox…</span>
{:else if guest.status === 'running' || guest.status === 'stopped'}
  <button class={guest.status === 'running' ? 'secondary' : 'primary'} disabled={unavailable} on:click={review}>
    <Icon name={guest.status === 'running' ? 'stop' : 'play'} size={14} />
    {guest.status === 'running' ? 'Shut down' : 'Start'}
  </button>
  {#if stale && !$statsError}<span class="muted">Refresh to enable power controls.</span>{/if}
{/if}

<dialog bind:this={dialog} aria-labelledby="power-title" aria-describedby="power-effect" on:close={() => reviewed = null}>
  {#if reviewed}
    {@const start = reviewed.status === 'stopped'}
    <h2 id="power-title">{start ? 'Start' : 'Shut down'} {reviewed.name}?</h2>
    <p>{reviewed.type === 'qemu' ? 'VM' : 'LXC'} {reviewed.vmid} · {reviewed.node} · {reviewed.status}</p>
    {#if start}
      <p id="power-effect">This guest will start using node resources and may bring services online.</p>
    {:else}
      <p id="power-effect" class="warning">A graceful shutdown will take this guest’s services offline. You could lose Hostable or LAN access and need to start the guest from the Proxmox console.</p>
      <label>Type guest ID <strong>{reviewed.vmid}</strong> to confirm
        <input type="text" inputmode="numeric" maxlength="9" autocomplete="off" spellcheck="false" bind:value={typedID} />
      </label>
    {/if}
    {#if changed || stale || $statsError}
      <p role="alert">Guest data changed or expired. Cancel and refresh before continuing.</p>
    {/if}
    <div>
      <button class="secondary" on:click={() => dialog.close()}>Cancel</button>
      <button class="primary" class:shutdown={!start} disabled={unavailable || !!changed || (!start && typedID !== String(reviewed.vmid))} on:click={apply}>
        {start ? 'Confirm start' : 'Confirm shutdown'}
      </button>
    </div>
  {/if}
</dialog>

<style>
  dialog { margin: auto; width: min(425px, calc(100vw - 32px)); background: var(--panel); color: var(--text);
    border: 1px solid #41494e; border-radius: 12px; padding: 22px; box-shadow: 0 30px 80px #0006; overflow-wrap: anywhere; }
  dialog::backdrop { background: #06090cbf; }
  dialog p { font-size: 13px; line-height: 1.6; }
  #power-effect { margin-top: 16px; }
  .warning { color: var(--warn); }
  label { display: block; margin-top: 16px; }
  input { display: block; margin-top: 6px; width: 100%; }
  div { margin-top: 22px; display: flex; justify-content: flex-end; gap: 9px; flex-wrap: wrap; }
  button.shutdown { background: var(--warn); color: var(--bg); }
  span { font-size: 13px; }
</style>
