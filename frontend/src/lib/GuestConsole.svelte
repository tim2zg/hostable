<script lang="ts">
  import { onMount } from 'svelte';
  import { websocketUrl } from './api';
  import type { Terminal } from 'xterm';

  export let vmid: number;
  let host: HTMLDivElement;
  let status = 'Opening console…';
  let failed = false;

  onMount(() => {
    let disposed = false;
    let terminal: Terminal | undefined;
    let socket: WebSocket | undefined;
    let observer: ResizeObserver | undefined;

    async function connect() {
      const [{ Terminal }, { FitAddon }] = await Promise.all([
        import('xterm'), import('xterm-addon-fit'), import('xterm/css/xterm.css')
      ]);
      if (disposed) return;
      const term = terminal = new Terminal({
        theme: { background: '#101214', foreground: '#f3f5f6', cursor: '#79e5b7' },
        fontSize: 14, fontFamily: 'ui-monospace, Consolas, monospace'
      });
      const fit = new FitAddon();
      term.loadAddon(fit);
      term.open(host);
      fit.fit();
      observer = new ResizeObserver(() => { if (!disposed) fit.fit(); });
      observer.observe(host);
      const ws = socket = new WebSocket(websocketUrl('logs/' + vmid));
      ws.binaryType = 'arraybuffer';
      ws.onopen = () => {
        if (disposed) return;
        status = 'Connected';
        term.focus();
      };
      ws.onmessage = ({ data }) => {
        if (!disposed) term.write(typeof data === 'string' ? data : new Uint8Array(data));
      };
      ws.onerror = () => {
        failed = true;
        status = 'Unable to connect to this console.';
      };
      ws.onclose = () => {
        if (disposed) return;
        term.options.disableStdin = true;
        if (!failed) status = 'Connection closed';
      };
      term.onData(data => {
        if (ws.readyState === WebSocket.OPEN) ws.send(data);
      });
    }

    void connect().catch(() => {
      failed = true;
      status = 'Unable to open the terminal. Check the connection and try again.';
    });

    return () => {
      disposed = true;
      observer?.disconnect();
      socket?.close();
      terminal?.dispose();
    };
  });
</script>

<div class="console">
  <div class="caption">
    <strong>Console · LXC {vmid}</strong>
    <span role="status" class:failed>{status}</span>
  </div>
  <div class="terminal" bind:this={host}></div>
</div>

<style>
  .console { padding: 16px; }
  .caption { display: flex; justify-content: space-between; flex-wrap: wrap; gap: 8px; margin-bottom: 16px; }
  span { color: var(--muted); font-size: 13px; }
  .failed { color: var(--danger); }
  .terminal { height: clamp(250px, 55vh, 730px); padding: 12px; background: #101214; border-radius: 8px; overflow: hidden; }
</style>
