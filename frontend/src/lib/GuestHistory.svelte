<script lang="ts">
  import { onMount } from 'svelte';
  import { apiGet } from './api';
  import Icon from './Icon.svelte';

  export let vmid: number;
  type Sample = { time: number; cpu: number | null; memory: number | null };
  type Rrd = {
    time: number; cpu?: number; mem?: number; maxmem?: number; memused?: number; memtotal?: number;
  };

  const clock = new Intl.DateTimeFormat(undefined, { hour: '2-digit', minute: '2-digit' });
  const time = (sample: Sample) => clock.format(sample.time * 1000);
  const percent = (value: number | null) => value == null ? '—' : value.toFixed(1) + '%';
  const usable = (n: unknown): n is number => typeof n === 'number' && Number.isFinite(n);
  function sample(r: Rrd): Sample {
    const used = r.mem ?? r.memused;
    const total = r.maxmem ?? r.memtotal;
    return {
      time: r.time,
      cpu: usable(r.cpu) ? r.cpu * 100 : null,
      memory: usable(used) && usable(total) && total > 0 ? used / total * 100 : null
    };
  }

  // Leave gaps where Proxmox hasn't recorded a reading, including periods offline.
  function line(data: Sample[], key: 'cpu' | 'memory') {
    let drawing = false;
    return data.map((point, i) => {
      const value = point[key];
      if (value == null) {
        drawing = false;
        return '';
      }
      const command = drawing ? 'L' : 'M';
      drawing = true;
      const x = i * 100 / Math.max(1, data.length - 1);
      return command + x.toFixed(2) + ',' + (100 - Math.min(100, Math.max(0, value))).toFixed(2);
    }).join('');
  }

  let samples: Sample[] = [];
  let selected = 0;
  let loading = false;
  let error = '';
  const controller = new AbortController();
  $: cpuLine = line(samples, 'cpu');
  $: memoryLine = line(samples, 'memory');
  $: point = samples[selected];
  $: cursor = selected * 100 / Math.max(1, samples.length - 1);

  function inspect(event: PointerEvent & { currentTarget: HTMLInputElement }) {
    if (event.pointerType !== 'mouse' || event.buttons) return;
    const { left, width } = event.currentTarget.getBoundingClientRect();
    selected = Math.round(Math.max(0, Math.min(1, (event.clientX - left) / width)) * (samples.length - 1));
  }

  async function load() {
    if (loading || document.hidden) return;
    loading = true;
    try {
      const result = await apiGet('/lxcs/' + vmid + '/rrddata', controller.signal);
      if (!Array.isArray(result?.data)) throw new Error(result?.message || 'No measurements returned.');
      samples = (result.data as Rrd[]).filter(row => usable(row.time)).map(sample);
      selected = samples.findLastIndex(row => row.cpu !== null || row.memory !== null);
      error = '';
    } catch (e) {
      if (!controller.signal.aborted) error = e instanceof Error ? e.message : 'Unable to load history.';
    } finally {
      loading = false;
    }
  }

  onMount(() => {
    void load();
    const timer = window.setInterval(load, 60000);
    document.addEventListener('visibilitychange', load);
    return () => {
      window.clearInterval(timer);
      document.removeEventListener('visibilitychange', load);
      controller.abort();
    };
  });
</script>

<section>
  <header>
    <h2>Last hour</h2>
    {#if point}
      <div class="legend">
        <time>{time(point)}</time>
        <span>CPU <b>{percent(point.cpu)}</b></span>
        <span class="memory">Memory <b>{percent(point.memory)}</b></span>
      </div>
    {/if}
  </header>
  {#if error}
    <p role="alert">{error}
      <button class="secondary" disabled={loading} on:click={load}><Icon name="refresh" size={14} /> Retry</button>
    </p>
  {/if}
  {#if point}
    <div class="chart">
      {#each [100, 75, 50, 25, 0] as tick}
        <div class="grid" style:top={100 - tick + '%'}><span>{tick}%</span></div>
      {/each}
      <svg viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true">
        <path d={cpuLine} stroke="var(--accent)" />
        <path d={memoryLine} stroke="var(--memory)" />
      </svg>
      <div class="cursor" style:left={cursor + '%'}>
        {#if point.cpu != null}<i style:bottom={point.cpu + '%'}></i>{/if}
        {#if point.memory != null}<i class="memory" style:bottom={point.memory + '%'}></i>{/if}
      </div>
      <input type="range" min="0" max={samples.length - 1} bind:value={selected} on:pointermove={inspect}
        aria-label="Read usage by minute"
        aria-valuetext={time(point) + ', CPU ' + percent(point.cpu) + ', memory ' + percent(point.memory)} />
    </div>
    <div class="axis">
      {#each [0, 0.25, 0.5, 0.75, 1] as fraction}
        <span>{time(samples[Math.round((samples.length - 1) * fraction)])}</span>
      {/each}
    </div>
  {:else if !error}
    <p>{loading ? 'Loading measurements…' : 'No measurements in the last hour.'}</p>
  {/if}
</section>

<style>
  section { --memory: #8dbaf8; padding: 20px; }
  header, .legend, .axis { display: flex; align-items: center; justify-content: space-between; flex-wrap: wrap; gap: 12px; }
  h2 { font-size: 16px; margin: 0; }
  .legend, p { color: var(--muted); font-size: 13px; }
  .legend, .axis, .chart { font-variant-numeric: tabular-nums; }
  .legend span::before, .cursor i { display: inline-block; content: ''; width: 8px; height: 8px; border-radius: 50%; background: var(--accent); margin-right: 6px; }
  .legend .memory::before, .cursor .memory { background: var(--memory); }
  b { color: var(--text); margin-left: 3px; font-weight: 550; }
  .chart { position: relative; height: 182px; margin: 30px 8px 0 42px; }
  .axis, .grid { color: var(--muted); font-size: 11px; }
  .axis { margin: 12px 0 0 40px; gap: 2px; }
  .grid { position: absolute; width: 100%; border-top: 1px solid var(--line); }
  .grid span { position: absolute; right: calc(100% + 8px); transform: translateY(-50%); }
  svg, input { position: absolute; inset: 0; height: 100%; width: 100%; }
  svg { overflow: visible; }
  path { fill: none; vector-effect: non-scaling-stroke; stroke-width: 2; stroke-linejoin: round; }
  .cursor { position: absolute; top: 0; bottom: 0; border-left: 1px dashed var(--muted); }
  .cursor i { position: absolute; transform: translate(-55%, 50%); }
  input { cursor: crosshair; opacity: 0; margin: 0; padding: 0; }
  .chart:focus-within { outline: 1px solid var(--accent); outline-offset: 5px; }
  p { margin: 16px 0 0; }
  p[role=alert] { color: var(--warn); }
  @media(max-width: 650px) {
    .axis span:nth-child(even) { display: none; }
    .legend { font-size: 12px; }
    section { padding: 14px; }
  }
</style>
