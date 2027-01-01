<script lang="ts" module>
  const paths: Record<string, string> = {
    overview: 'M3 3h7v8H3zM14 3h7v5h-7zM3 15h7v6H3zM14 12h7v9h-7z',
    server: 'M3 4h18v6H3zM3 14h18v6H3zM6 7h.5M6 17h.5M10 7h4M10 17h4',
    box: 'm12 2 9 5v10l-9 5-9-5V7zM3 7l9 5 9-5M12 12v10M7.5 4.5l9 5',
    updates: 'M20 5v5h-5M4 19v-5h5M20 10a8.2 8.2 0 0 0-15.5-1M4 14a8.2 8.2 0 0 0 15.5 1',
    refresh: 'M21 4v6h-6M21 10a9 9 0 1 0-.65 6',
    lock: 'M5 10h14v11H5zM8 10V7a4 4 0 0 1 8 0v3M12 14v3',
    search:'M17 10a7 7 0 1 1-14 0 7 7 0 1 1 14 0zm-2 5 6 6',
    close:'m6 6 12 12M6 18 18 6', plus:'M5 12h14m-7-7v14', menu:'M3 5h18M3 12h18M3 19h18',
    cpu:'M5 5h14v14H5zM9 9h6v6H9zM9 2v3M15 2v3M9 19v3M15 19v3M2 9h3m-3 6h3m14-6h3m-3 6h3',
    memory:'M2 6h20v12H2v-4a2 2 0 0 0 0-4zM6 10v3m4-3v3m4-3v3m4-3v3M7 18v-1m5 1v-1m5 1v-1',
    disk:'M2 13 5 5h14l3 8v6H2zM2 13h20M6 16h.1M10 16h.1',
    database:'M4 6a8 3 0 1 0 16 0 8 3 0 0 0-16 0v12a8 3 0 0 0 16 0V6M4 12a8 3 0 0 0 16 0',
    chevron:'m9 6 6 6-6 6', back:'M20 12H4m6-6-6 6 6 6', arrow:'M4 12h16m-6-6 6 6-6 6',
    down:'m6 9 6 6 6-6', external:'M13 5H5v14h14v-8M11 13 21 3m-6 0h6v6',
    terminal:'m4 6 6 6-6 6m9 0h7', filter:'M3 5h18M6 12h12M9 19h6',
    check:'m4 12 5 5L20 6', clock:'M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0M12 7v5l3 2',
    activity:'M2 12h5l3-9 4 18 3-9h5',
    alert:'M12 3 1.5 21h21zM12 10v4m0 3v.2',
    settings:'M9.5 5 10 2.5h4l.5 2.5 2 1.2L19 5.4l2 3.4L19 11v2l2 2.2-2 3.4-2.5-.8-2 1.2-.5 2.5h-4L9.5 19l-2-1.2-2.5.8-2-3.4L5 13v-2L3 8.8l2-3.4 2.5.8zM15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0',
    play:'M6 4v16l13-8z', stop:'M5 5h14v14H5z',
    copy:'M8 8h12v13H8zM4 16H3V3h12v1',
    trash:'M3 6h18M9 6V3h6v3M6 6l1 15h10l1-15M10 10v7m4-7v7',
    shield:'m12 2 8 3v6q0 7-8 11-8-4-8-11V5zM8.5 12l2.5 2.5 5-5',
    network:'M9 2h6v6H9zM2 16h6v6H2zM16 16h6v6h-6zM12 8v4m-7 4v-4h14v4',
    convert:'M3 7h17l-4-4m4 14H3l4 4M3 7v4m17 2v4',
    catalog:'M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 17.5h7M17.5 14v7',
    logout:'M10 4H4v16h6m-1-8h12l-4-4m4 4-4 4',
    monitor:'M2 4h20v13H2zM8 21h8m-4-4v4',
    history:'M3 4v6h6M3 10a9 9 0 1 1 1 7m8-10v5l4 2',
    info:'M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0M12 11v5m0-9v.2'
  };
</script>

<script lang="ts">
  export let name: string;
  export let size = 17;
</script>

<svg aria-hidden="true" width={size} height={size} viewBox="0 0 24 24" fill="none"
  stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">
  <path d={paths[name]} />
</svg>

<style>
  svg { flex: none; vertical-align: middle; }
</style>
