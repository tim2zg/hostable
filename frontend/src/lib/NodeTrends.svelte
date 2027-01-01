<script module lang="ts">
  export type Sample = {time:number; cpu?:number; memused?:number; memtotal?:number; rootused?:number; roottotal?:number;
    netin?:number; netout?:number; iowait?:number; loadavg?:number; memavailable?:number; swaptotal?:number; swapused?:number};
</script>

<script lang="ts">
  export let points: Sample[];
  export let bytes: (value?: number|null) => string;
  const count = (n?:number) => n == null ? '—' : n.toFixed(2);
  const percent = (n?:number) => n == null ? '—' : +(100*n).toFixed(2) + '%';
  const rate = (n?:number) => n == null ? '—' : bytes(n)+'/s';
  const clock = (t:number) => new Date(t*1000).toLocaleTimeString([],{hour:'2-digit',minute:'2-digit'});
  const metrics = [
    {name:'Network',fields:['netin','netout'],labels:['In','Out'],format:rate},
    {name:'Load',fields:['loadavg'],labels:['Load average'],format:count},
    {name:'I/O wait',fields:['iowait'],labels:['I/O wait'],format:percent},
    {name:'Available',fields:['memavailable'],labels:['Memory available'],format:bytes},
    {name:'Swap',fields:['swapused'],labels:['Swap used'],format:bytes}
  ] as const;
  function line(vals:(number|undefined)[],max:number) {
    let path='', next='M';
    vals.forEach((v,i)=>{
      if(v==null || !Number.isFinite(v)){next='M';return}
      path+=next+(1000*i/(vals.length-1)).toFixed(1)+' '+(98-94*v/(max||1)).toFixed(2);
      next='L';
    });
    return path;
  }
  let pick = 'Network';
  let cursor: number|null = null;
  $: available = metrics.filter(m=>m.fields.some(k=>points.some(p=>p[k]!=null)));
  $: metric = available.find(m=>m.name===pick) || available[0];
  $: fields = metric?.fields ?? [];
  $: lines = fields.map(k=>points.map(p=>p[k]));
  $: ymax = Math.max(0,...lines.flat().map(y=>y??0));
  $: latest = points.findLastIndex(p=>fields.some(k=>p[k]!=null));
  $: index = cursor == null ? latest : Math.min(points.length-1,cursor);
  $: reading = points[index];
  $: values = fields.map((field,i)=>metric.labels[i]+' '+metric.format(reading?.[field]));
  $: summary = points.findLast(p=>p.loadavg!=null || p.memavailable!=null || p.iowait!=null || p.swapused!=null);
  function hover(e:PointerEvent & {currentTarget:HTMLInputElement}) {
    if(e.pointerType!=='mouse')return;
    const rect=e.currentTarget.getBoundingClientRect();
    cursor=Math.round((points.length-1)*Math.min(1,Math.max(0,(e.clientX-rect.left)/rect.width)));
  }
</script>

{#if available.length && points.length>1 && reading}
  <section class="panel telemetry" aria-label="Node history">
    <div class="timeline">
      <div class="head">
        <select aria-label="History metric" value={metric.name} on:change={e=>{pick=e.currentTarget.value;cursor=null}}>
          {#each available as m}<option>{m.name}</option>{/each}
        </select>
        <span>1h</span>
        <div class="legend">
          {#each values as value,i}<b class:out={i===1}>{value}</b>{/each}
        </div>
      </div>
      <div class="chart">
        <svg aria-hidden="true" viewBox="0 0 1000 100" preserveAspectRatio="none">
          <path class="grid" d="M0 3h1000M0 50h1000M0 98h1000"/>
          {#each lines as pointsLine,i}
            <path class:out={i===1} d={line(pointsLine,ymax)} />
          {/each}
        </svg>
        <span class="marker" style:left={100*index/(points.length-1)+'%'}></span>
        <input type="range" min="0" max={points.length-1} value={index} aria-label="Inspect history"
          aria-valuetext={clock(reading.time)+' '+values.join(', ')}
          on:input={e=>cursor=+e.currentTarget.value} on:pointermove={hover}
          on:pointerleave={()=>cursor=null} on:blur={()=>cursor=null}/>
      </div>
      <div class="axis">
        <span>{clock(points[0].time)}</span>
        <span>Peak {metric.format(ymax)}</span>
        <strong>{cursor==null?'Latest':'At'} {clock(reading.time)}</strong>
      </div>
    </div>
    {#if summary}
      <dl>
        <div><dt>Load average</dt><dd>{count(summary.loadavg)}</dd></div>
        <div><dt>I/O wait</dt><dd>{percent(summary.iowait)}</dd></div>
        <div><dt>RAM available</dt><dd>{bytes(summary.memavailable)}</dd></div>
        <div><dt>Swap used</dt><dd>{bytes(summary.swapused)}{summary.swaptotal!=null?' / '+bytes(summary.swaptotal):''}</dd></div>
      </dl>
    {/if}
  </section>
{/if}

<style>
  .telemetry { display:flex; gap:20px; padding:14px 18px; margin-top:16px; font-size:12px; color:var(--muted) }
  .timeline { flex:1; min-width:0 }
  .head,.axis,.legend,dl div { display:flex; align-items:center; justify-content:space-between; flex-wrap:wrap; gap:6px 12px }
  .head { justify-content:flex-start }
  select { padding:4px 7px; min-height:28px; font-size:13px; color:var(--text); cursor:pointer; background:var(--raised) }
  .legend { margin-left:auto; justify-content:start }
  b,path { color:var(--accent); font-weight:550 }
  .out { color:#8dbdff }
  .chart { position:relative; height:64px; margin:10px 0 5px }
  svg,input { position:absolute; inset:0; width:100%; height:100% }
  input { opacity:0; cursor:crosshair; padding:0 }
  .chart:focus-within { outline:1px solid var(--accent); outline-offset:2px }
  path { fill:none; stroke:currentColor; stroke-width:1.7; stroke-linejoin:round; vector-effect:non-scaling-stroke }
  .grid { color:#393e43; stroke-width:1; stroke-dasharray:3 4 }
  .marker { position:absolute; top:0; bottom:0; border-left:1px solid #a1abb599 }
  strong,dd { color:var(--text); font-weight:500 }
  .axis { font-size:11px }
  dl { width:30%; min-width:226px; display:grid; align-content:space-between; border-left:1px solid var(--line); padding:4px 0 4px 20px }
  dd { font-size:13px }
  @media(max-width:745px) {
    .telemetry { flex-direction:column; gap:12px; padding:12px 14px; margin-top:10px }
    dl { width:auto; border-left:none; border-top:1px solid var(--line); padding:10px 0 0; gap:7px }
  }
  @media(max-width:440px){.legend{width:100%; margin:1px 0 0; gap:6px 14px}}
</style>
