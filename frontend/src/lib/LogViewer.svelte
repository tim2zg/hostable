<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { apiGet, websocketUrl } from './api';
  import { readOnly } from './access';

  type Lxc = { id: number, name: string, status: string };
  const limit = 1000;
  let containers: Lxc[] = [];
  let selectedVmid = '';
  let logs: string[] = [];
  let pending: string[] = [];
  let frame = 0;
  let filterText = '';
  let paused = false;
  let autoScroll = true;
  let error = '';
  let state = 'Loading containers…';
  let socket: WebSocket | undefined;
  let logBox: HTMLElement;

  $: needle = filterText.toLowerCase();
  $: visible = needle ? logs.filter(line => line.toLowerCase().includes(needle)) : logs;

  function flush() {
    frame = 0;
    logs = logs.concat(pending).slice(-limit);
    pending = [];
    if (autoScroll) {
      void tick().then(() => {
        if (logBox) logBox.scrollTop = logBox.scrollHeight;
      });
    }
  }

  function disconnect() {
    socket?.close();
    socket = undefined;
  }

  function clear() {
    cancelAnimationFrame(frame);
    frame = 0;
    pending = [];
    logs = [];
  }

  function connect() {
    disconnect();
    if (!selectedVmid || paused || $readOnly) return;
    error = '';
    state = 'Connecting…';
    const decoder = new TextDecoder();
    const stream = new WebSocket(websocketUrl('logs/' + encodeURIComponent(selectedVmid)));
    stream.binaryType = 'arraybuffer';
    socket = stream;
    stream.onopen = () => { if (socket === stream) state = 'Waiting for output…'; };
    stream.onmessage = event => {
      if (socket !== stream) return;
      const line = typeof event.data === 'string' ? event.data : decoder.decode(event.data, { stream: true });
      pending.push(line);
      if (pending.length > limit) pending.shift();
      if (!frame) frame = requestAnimationFrame(flush);
    };
    stream.onclose = () => {
      if (socket !== stream) return;
      socket = undefined;
      paused = true;
      state = 'Stream closed';
    };
  }

  function choose(id: string) {
    clear();
    selectedVmid = id;
    connect();
  }

  function toggle() {
    paused = !paused;
    if (paused) {
      disconnect();
      state = 'Stream paused';
    } else connect();
  }

  onMount(() => {
    const controller = new AbortController();
    void apiGet('/lxcs', controller.signal).then((result: Lxc[]) => {
      if (controller.signal.aborted) return;
      containers = result;
      const first = containers.find(c => c.status === 'running') || containers[0];
      if (first) choose(String(first.id));
      else state = 'No containers found';
    }).catch(e => {
      if (!controller.signal.aborted) error = e.message;
    });
    return () => {
      controller.abort();
      disconnect();
      clear();
    };
  });
</script>

<div class="log-viewer">
  <header>
    <select aria-label="Container" value={selectedVmid} on:change={event => choose(event.currentTarget.value)} disabled={!containers.length}>
      {#each containers as container}
        <option value={String(container.id)}>{container.name} · {container.id}</option>
      {:else}
        <option value="">No containers found</option>
      {/each}
    </select>
    <button class="secondary" disabled={!selectedVmid || $readOnly} on:click={toggle}>
      {paused ? 'Resume stream' : 'Pause stream'}
    </button>
    <button class="secondary" on:click={clear} disabled={!logs.length}>Clear screen</button>
    <label><input type="checkbox" bind:checked={autoScroll}/> Auto-scroll</label>
    <input type="search" aria-label="Filter logs" placeholder="Filter logs" bind:value={filterText} />
  </header>

  <div class="output" bind:this={logBox}>
    {#if error}
      <p class="error" role="alert">{error}</p>
    {:else if $readOnly}
      <p class="muted">Streaming console output requires Proxmox console access.</p>
    {:else}
      {#each visible as line}
        <div class="line">{line}</div>
      {:else}
        <p class="muted">{logs.length ? 'No matching lines' : state}</p>
      {/each}
    {/if}
  </div>
</div>

<style>
  .log-viewer { min-width: 0; background: var(--panel); border: 1px solid var(--line); border-radius: 10px; }
  header, label { display: flex; align-items: center; gap: 8px; }
  header { padding: 12px; flex-wrap: wrap; border-bottom: 1px solid var(--line); }
  header select { max-width: 100%; width: auto; }
  label { color: var(--muted); font-size: 13px; }
  input[type="search"] { width: min(100%, 210px); margin-left: auto; }
  .output {
    height: clamp(260px, 60vh, 840px);
    font: 13px/1.55 ui-monospace, Consolas, monospace;
    padding: 16px;
    overflow: auto;
    background: var(--bg);
    border-radius: 0 0 10px 10px;
  }
  .line { white-space: pre-wrap; overflow-wrap: anywhere; }
  @media (max-width: 580px) { header select, input[type="search"] { width: 100%; } }
</style>
