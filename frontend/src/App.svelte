<script lang="ts">
  import './lib/platform.css';
  import { onMount, tick } from 'svelte';
  import { apiGet } from './lib/api';
  import { readOnly, stats, statsError, lastUpdate, defaultNode, refreshStats, setAccess, clearSession } from './lib/access';
  import Login from './lib/Login.svelte';
  import ToastRenderer from './lib/ToastRenderer.svelte';
  import Icon from './lib/Icon.svelte';

  const pages = [
    { id:'dashboard', icon:'overview', label:'Overview', group:'Workspace', load:()=>import('./lib/Dashboard.svelte') },
    { id:'lxc', icon:'box', label:'Guests', load:()=>import('./lib/LxcManager.svelte') },
    { id:'workloads', icon:'updates', label:'Updates', load:()=>import('./lib/Workloads.svelte') },
    { id:'jobs', icon:'history', label:'Activity', load:()=>import('./lib/Jobs.svelte') },
    { id:'converter', icon:'convert', label:'Docker to LXC', group:'Deploy', load:()=>import('./lib/Converter.svelte') },
    { id:'catalog', icon:'catalog', label:'Templates', load:()=>import('./lib/Catalog.svelte') },
    { id:'databases', icon:'database', label:'Databases', load:()=>import('./lib/DatabaseManager.svelte') },
    { id:'secureweb', icon:'shield', label:'SecureWeb', group:'Infrastructure', load:()=>import('./lib/SecureWebGateway.svelte') },
    { id:'opnsense', icon:'network', label:'OPNsense', load:()=>import('./lib/OpnDashboard.svelte') },
    { id:'operations', icon:'activity', label:'Health & recovery', load:()=>import('./lib/Operations.svelte') },
    { id:'settings', icon:'settings', label:'Settings', load:()=>import('./lib/Settings.svelte') }
  ];
  function findPage() {
    const hash = location.hash.slice(1);
    const id = hash === 'settings/opnsense' ? 'workloads' : hash.split('/')[0];
    return pages.find(p => p.id === id) || pages[0];
  }

  let page = findPage();
  let signedIn = false;
  let checking = true;
  let unavailable = false;
  let sidebarOpen = false;
  let dialog: HTMLDialogElement;
  let query = '';
  let searchInput: HTMLInputElement;
  let matchIndex = 0;
  let main: HTMLElement;
  let timer: number;
  let menuButton: HTMLButtonElement;
  let sidebar: HTMLElement;
  $: document.title = signedIn ? page.label + ' · Hostable' : 'Hostable';
  $: limited = $readOnly && $stats?.guests.some(g => g.canPower === true && !g.template);
  $: results = [
    ...pages.map(p => ({id:p.id, icon:p.icon, name:p.label, detail:'Page'})),
    ...($stats?.guests || []).map(g => ({id:'lxc/' + g.vmid, icon:g.type === 'lxc' ? 'box' : 'monitor',
      name:g.name || 'Guest ' + g.vmid, detail:(g.type === 'lxc' ? 'LXC ' : 'VM ') + g.vmid + ' · ' + g.node}))
  ].filter(r => (r.name + ' ' + r.detail + ' ' + r.id).toLowerCase().includes(query.toLowerCase().trim())).slice(0,12);

  function poll() {
    window.clearInterval(timer);
    if (!signedIn || document.hidden) return;
    const frequent = page.id === 'dashboard' || page.id === 'lxc';
    if (!$lastUpdate || Date.now() - $lastUpdate > (frequent ? 10000 : 60000)) void refreshStats();
    if (frequent) timer = window.setInterval(refreshStats, 15000);
  }
  function navigate() {
    sidebarOpen = false;
    dialog?.close();
    const next = findPage();
    if (next.id !== page.id) {
      page = next;
      window.scrollTo(0,0);
      void tick().then(() => main?.focus({preventScroll:true}));
    }
    poll();
  }
  function signOut() {
    signedIn = false;
    localStorage.removeItem('hostable_token');
    clearSession();
    sidebarOpen = false;
    query = '';
    window.clearInterval(timer);
  }
  function signIn() {
    signedIn = true;
    poll();
  }
  async function verify() {
    checking = true;
    unavailable = false;
    if (localStorage.getItem('hostable_token')) {
      try {
        setAccess(await apiGet('/verify'));
        signIn();
      } catch {
        unavailable = !!localStorage.getItem('hostable_token');
      }
    }
    checking = false;
  }
  async function search() {
    query = '';
    matchIndex = 0;
    sidebarOpen = false;
    if (Date.now() - $lastUpdate > 15000) void refreshStats();
    dialog.showModal();
    await tick();
    searchInput.focus();
  }
  function shortcut(e: KeyboardEvent) {
    if (!signedIn || !dialog || (!dialog.open && document.querySelector('dialog[open]'))) return;
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      if (dialog.open) dialog.close(); else void search();
    } else if (e.key === 'Escape' && sidebarOpen) {
      sidebarOpen = false;
      menuButton?.focus();
    }
  }
  async function selectResult(e: KeyboardEvent) {
    if (e.key === 'Enter' && results[matchIndex]) {
      location.hash = results[matchIndex].id;
      dialog.close();
    } else if (['ArrowDown','ArrowUp'].includes(e.key) && results.length) {
      e.preventDefault();
      matchIndex = (matchIndex + (e.key === 'ArrowDown' ? 1 : -1) + results.length) % results.length;
      await tick();
      dialog.querySelector('.chosen')?.scrollIntoView({block:'nearest'});
    }
  }
  async function openMenu() {
    sidebarOpen = true;
    await tick();
    sidebar.querySelector<HTMLElement>('[aria-current]')?.focus();
  }
  onMount(() => {
    void verify();
    const desktop = window.matchMedia('(min-width: 951px)');
    const closeMenu = () => { if (desktop.matches) sidebarOpen = false; };
    desktop.addEventListener('change', closeMenu);
    window.addEventListener('hostable-logout', signOut);
    document.addEventListener('visibilitychange', poll);
    return () => {
      desktop.removeEventListener('change', closeMenu);
      window.removeEventListener('hostable-logout', signOut);
      document.removeEventListener('visibilitychange', poll);
      window.clearInterval(timer);
      clearSession();
    };
  });
</script>

<svelte:window on:hashchange={navigate} on:keydown={shortcut} />
{#if checking}
  <div class="splash" role="status">Connecting to Hostable…</div>
{:else if unavailable}
  <div class="splash"><p>Hostable is unreachable. Your session is saved.</p><button on:click={verify}>Retry</button></div>
{:else if !signedIn}
  <Login on:login={signIn} />
{:else}
  <div class="shell">
    {#if sidebarOpen}<button class="veil" aria-label="Close menu" on:click={() => {sidebarOpen = false; menuButton.focus()}}></button>{/if}
    <aside id="primary-nav" class:opened={sidebarOpen} bind:this={sidebar}>
      <a class="brand" href="#dashboard" on:click={() => sidebarOpen = false}><img alt="" src="/favicon.svg" width="30" height="30" /> Hostable</a>
      <nav aria-label="Main">
        {#each pages as item}
          {#if item.group}<div class="eyebrow">{item.group}</div>{/if}
          <a href={'#'+item.id} class:bottom={item.id==='settings'} aria-current={page.id === item.id ? 'page' : undefined} on:click={() => sidebarOpen = false}>
            <Icon name={item.icon} />{item.label}
          </a>
        {/each}
      </nav>
      <button class="signout" on:click={signOut}><Icon name="logout"/> Sign out</button>
    </aside>

    <div class="workspace" inert={sidebarOpen}>
      <header>
        <button class="menu" aria-label="Open navigation" aria-controls="primary-nav" aria-expanded={sidebarOpen} bind:this={menuButton} on:click={openMenu}><Icon name="menu" size={21}/></button>
        <a class="node" href="#dashboard"><Icon name="server" size={16}/> {$defaultNode || 'Proxmox'}</a>
        <span class="crumb"><Icon name="chevron" size={13} /> {page.label}</span>
        <div class="tools">
          {#if limited}
            <a class="access limited" href="#settings" title="View guests with start and graceful shutdown access"><Icon name="shield" size={14} /> Limited power</a>
          {:else if $readOnly}
            <a class="access" href="#settings" title="Proxmox actions are limited to read-only access"><Icon name="lock" size={13} /> Read-only</a>
          {/if}
          <button class="search" aria-label="Search guests and pages" on:click={search}><Icon name="search" size={16}/> <span>Find anything</span><kbd>Ctrl K</kbd></button>
        </div>
      </header>
      <main class="main-content" tabindex="-1" bind:this={main}>
        {#if $statsError && page.id !== 'lxc'}<div role="alert" class="outage">{$statsError} {#if $lastUpdate}Showing data from {new Date($lastUpdate).toLocaleTimeString()}.{/if} <button on:click={refreshStats}>Retry</button></div>{/if}
        {#await page.load()}
          <p class="muted" role="status">Opening {page.label}…</p>
        {:then view}
          <svelte:component this={view.default} />
        {:catch}
          <div class="panel" role="alert">Unable to load this page. <button on:click={() => location.reload()}>Reload Hostable</button></div>
        {/await}
      </main>
    </div>
  </div>
  <dialog aria-label="Find guests and pages" bind:this={dialog}>
    <div class="find"><Icon name="search" size={19} />
      <input bind:this={searchInput} bind:value={query} on:input={() => matchIndex=0} on:keydown={selectResult} placeholder="Find a guest, ID or page" aria-label="Find a guest, ID or page" />
      <button on:click={() => dialog.close()} aria-label="Close search"><Icon name="close"/></button>
    </div>
    <section>
      {#each results as r, i}
        <a class:chosen={matchIndex===i} href={'#'+r.id} on:click={() => dialog.close()}><Icon name={r.icon} />{r.name}<small>{r.detail}</small></a>
      {:else}<p class="muted">No results. Try a different name or guest ID.</p>{/each}
    </section>
  </dialog>
  <ToastRenderer />
{/if}

<style>
  .splash { height: 100dvh; display: flex; align-items: center; justify-content: center; gap: 14px; color: var(--muted) }
  .shell { display: grid; grid-template-columns: 210px minmax(0,1fr); min-height: 100dvh }
  aside { position: sticky; top: 0; height: 100dvh; padding: 0 13px 16px; background: #141618; border-right: 1px solid var(--line); overflow-y: auto; display: flex; flex-direction: column; z-index: 60 }
  .brand { display: flex; align-items: center; gap: 9px; color: var(--text); padding-left: 10px; min-height: 66px; font-size: 21px; font-weight: 660; letter-spacing: -.045em }
  nav { display: flex; flex: 1; flex-direction: column; gap: 3px; padding-bottom: 3px }
  nav .eyebrow { font-size: 10px; color: #8d979f; letter-spacing: .11em; margin: 24px 12px 7px }
  nav .eyebrow:first-child { margin-top: 17px }
  nav a, .signout, dialog a { display: flex; align-items: center; justify-content: start; gap: 11px; padding: 0 12px; background: none; border: none; border-radius: 7px; min-height: 38px; font-size: 13px; font-weight: 500; color: #bcc4cb }
  .signout { color: var(--muted); flex: none }
  nav a.bottom { margin-top: auto }
  nav a:nth-last-child(2) { margin-bottom: 30px }
  .shell a:hover, dialog a:hover { text-decoration: none }
  nav a:hover,.signout:hover:enabled, dialog a:hover { color: var(--text); background: var(--raised) }
  nav a[aria-current],dialog a.chosen { color: var(--accent); background: #1c332d }
  header { height: 60px; padding-inline: clamp(18px,2.6vw,44px); position: sticky; top: 0; z-index: 30; display: flex; align-items: center; gap: 13px; border-bottom: 1px solid var(--line); background: var(--bg); font-size: 13px }
  .node, .crumb, .access, .tools { display: flex; align-items: center; gap: 9px; color: var(--muted) }
  .node { font-weight: 550; color: var(--text); overflow: hidden }
  .node:hover,.access:hover { color: var(--accent) }
  .tools { margin-left: auto; gap: 17px }
  .access.limited { color: var(--accent) }
  .access { font-size: 12px; gap: 6px; white-space: nowrap }
  .search { width: 216px; padding: 6px 7px 6px 10px; justify-content: flex-start; background: var(--panel); color: var(--muted); font-weight: 400; border-color: var(--line); min-height: 32px }
  kbd { font: 11px/1.6 var(--mono); color: var(--muted); margin-left: auto; border: 1px solid #394047; padding-inline: 5px; border-radius: 4px }
  main { padding: 28px clamp(18px,2.6vw,44px) 54px; max-width: 1510px; margin: auto; outline: none }
  .menu,.veil { display: none }
  .outage { border: 1px solid #795237; color: var(--warn); background: #281f16; margin-bottom: 17px; border-radius: 8px; padding: 10px 16px }
  .outage button { margin-left: 8px }
  dialog { position: fixed; top: 10vh; margin: 0 auto; border: 1px solid #41494e; background: var(--panel); color: var(--text); padding: 0; border-radius: 12px; width: min(92vw,530px); box-shadow: 0 30px 80px #0006 }
  dialog::backdrop { background: #06090cbf }
  dialog section { max-height: 58vh; overflow-y: auto; padding: 9px }
  dialog a { min-height: 41px; overflow-wrap: anywhere }
  dialog small { margin-left: auto; color: var(--muted) }
  dialog p { padding: 18px }
  .find { display: flex; align-items: center; padding: 10px 16px; border-bottom: 1px solid var(--line); color: var(--muted) }
  .find input { flex: 1; color: var(--text); border: none; background: none; outline: none; font-size: 16px }
  .find button,.menu { border: none; background: none; padding: 6px }
  @media (max-width: 950px) {
    .shell { grid-template-columns: 1fr }
    aside { display: none; position: fixed; left: 0; width: min(274px,85vw); z-index: 80 }
    aside.opened { display: flex }
    .veil,.veil:hover:enabled { display: block; border: none; border-radius: 0; background: #050709b3; position: fixed; inset: 0; z-index: 70 }
    .menu { display: flex; margin-left: -6px }
    .workspace { min-width: 0 }
  }
  @media (max-width: 680px) {
    header { height: 53px; gap: 10px; padding-inline: 16px }
    .tools { gap: 11px }
    .search { width: 34px; height: 34px; padding: 0; justify-content: center }
    .search span, kbd, .crumb { display: none }
    main { padding: 20px 15px 44px }
  }
</style>
