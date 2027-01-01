<script lang="ts">
  let {values, color = 'var(--accent)'}: {values: (number | null)[]; color?: string} = $props();
  const gradient = $props.id();
  function draw(points: (number|null)[]) {
    const valid = points.filter((v): v is number => v != null && Number.isFinite(v));
    if (valid.length < 2) return {line:'',area:''};
    const min = Math.max(0, Math.min(...valid) - 1);
    const scale = 40 / Math.max(4, Math.max(...valid) - min + 1);
    let line = '', area = '', first = '', last = '';
    function close() {
      if (first) area += 'L' + last + ' 48H' + first + 'Z';
      first = '';
    }
    points.forEach((p, i) => {
      if (p == null || !Number.isFinite(p)) { close(); return; }
      const x = (200 * i / (points.length - 1)).toFixed(2);
      const pt = (first ? 'L' : 'M') + x + ' ' + (44 - (p-min)*scale).toFixed(1);
      line += pt;
      area += pt;
      first ||= x;
      last = x;
    });
    close();
    return {line,area};
  }
  const paths = $derived(draw(values));
</script>

<svg aria-hidden="true" viewBox="0 0 200 48" preserveAspectRatio="none" width="100%" height="100%">
  <defs><linearGradient id={gradient} x1="0" y1="0" x2="0" y2="1">
    <stop stop-color={color} stop-opacity=".28"/>
    <stop offset="1" stop-color={color} stop-opacity=".02"/>
  </linearGradient></defs>
  <path d={paths.area} fill={'url(#'+gradient+')'}/>
  <path d={paths.line} stroke={color} stroke-width="1.6" fill="none" stroke-linejoin="round" vector-effect="non-scaling-stroke"/>
</svg>
