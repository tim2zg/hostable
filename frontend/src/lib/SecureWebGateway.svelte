<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { apiGet, apiPost, apiDelete } from './api';
  import { stats } from './access';
  import Icon from './Icon.svelte';
  import GatewayHelp from './GatewayHelp.svelte';

  type Route = {
    domain: string;
    target_ip: string;
    target_port: number;
    service_name: string;
    vmid: number;
    mode: string;
    created_at?: string | null;
  };

  type GatewayStatus = {
    configured: boolean;
    connected: boolean;
    gateway_url: string;
    routes_source: 'live' | 'cached' | 'unavailable';
    routes: Route[];
    problem: string | null;
  };

  const domainLabel = /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/;
  const ipv4Part = /^(0|[1-9]\d{0,2})$/;
  const ipv6Characters = /^[a-f\d:.]+$/i;
  const controlCharacter = /[\u0000-\u001f\u007f-\u009f]/u;

  let status: GatewayStatus | null = null;
  let checkedAt: Date | null = null;
  let loading: AbortController | null = null;
  let refreshError = '';
  let actionError = '';
  let notice = '';
  let mounted = false;

  let dialog: HTMLDialogElement;
  let original: Route | null = null;
  let action: 'add' | 'edit' | 'duplicate' | 'remove' = 'add';
  let domain = '';
  let address = '';
  let port: number | undefined = 80;
  let vmid: number | undefined;
  let serviceName = '';
  let formError = '';
  let saving = false;
  let view: 'routes' | 'diagnostics' | 'setup' = 'routes';
  let query = '';
  let guest = '';
  let order = 'domain';

  const collator = new Intl.Collator(undefined, { sensitivity: 'base', numeric: true });
  $: guests = new Map(($stats?.guests ?? []).map(g => [g.vmid, g]));
  $: routes = status?.routes ?? [];
  $: vmids = [...new Set(routes.map(route => route.vmid))].sort((a, b) => a - b);
  $: filtered = routes.filter(route => (!guest || String(route.vmid) === guest) &&
    [route.domain, route.service_name, upstream(route), route.vmid, guests.get(route.vmid)?.name]
      .join(' ').toLowerCase().includes(query.trim().toLowerCase())
  ).sort((a, b) => {
    if (order === 'guest') return a.vmid - b.vmid || collator.compare(a.domain, b.domain);
    if (order === 'service') return collator.compare(a.service_name, b.service_name);
    return collator.compare(a.domain, b.domain);
  });
  $: selectedGuest = vmid ? guests.get(vmid) : undefined;
  $: connection = refreshError ? 'Status unknown' : !status ? 'Checking…'
    : !status.configured ? 'Setup required' : status.connected ? 'Connected' : 'Disconnected';

  $: canManage = status?.configured === true && status.connected && status.routes_source === 'live' && !refreshError;
  $: busy = loading !== null || saving;

  function message(error: unknown) {
    return error instanceof Error ? error.message : String(error);
  }

  function isIpLiteral(ip: string) {
    if (ip.includes(':')) {
      if (!ipv6Characters.test(ip)) return false;
      try {
        new URL('http://[' + ip + ']');
        return true;
      } catch {
        return false;
      }
    }
    const parts = ip.split('.');
    return parts.length === 4 && parts.every(part => ipv4Part.test(part) && Number(part) <= 255);
  }

  function upstream(route: Route) {
    const address = route.target_ip.includes(':') ? '[' + route.target_ip + ']' : route.target_ip;
    return address + ':' + route.target_port;
  }

  async function refresh() {
    if (loading) return false;
    const controller = new AbortController();
    const timeout = window.setTimeout(() => controller.abort(), 20000);
    loading = controller;
    try {
      const snapshot: GatewayStatus = await apiGet('/secureweb/status', controller.signal);
      if (!mounted) return false;
      if (!Array.isArray(snapshot.routes)) throw new Error('Hostable returned an invalid gateway status.');
      if (!snapshot.configured && view === 'routes') view = 'setup';
      else if (snapshot.configured && status && !status.configured) view = 'routes';
      if (guest && !snapshot.routes.some(route => String(route.vmid) === guest)) guest = '';
      status = snapshot;
      checkedAt = new Date();
      refreshError = '';
      return snapshot.configured && snapshot.connected && snapshot.routes_source === 'live';
    } catch (error) {
      if (mounted) refreshError = controller.signal.aborted ? 'The status check timed out.' : message(error);
      return false;
    } finally {
      window.clearTimeout(timeout);
      loading = null;
    }
  }

  function resetFilters() {
    query = '';
    guest = '';
  }

  async function openDialog(next: typeof action, route: Route | null = null) {
    if (!canManage || busy) return;
    action = next;
    original = route;
    domain = next === 'duplicate' ? '' : route?.domain ?? '';
    address = route?.target_ip ?? '';
    port = route?.target_port ?? 80;
    vmid = route?.vmid;
    serviceName = route?.service_name ?? '';
    formError = '';
    actionError = '';
    notice = '';
    await tick();
    if (mounted) dialog.showModal();
  }

  // Edits and removals act on a known route. Recheck it before writing
  // in case another operator changed the target while this page was open.
  async function stillCurrent(route: Route) {
    const live = await refresh();
    if (!mounted) return false;
    const current = status?.routes.find(item => item.domain === route.domain);
    if (live && current && current.vmid === route.vmid &&
        current.target_ip === route.target_ip && current.target_port === route.target_port &&
        current.service_name === route.service_name && current.created_at === route.created_at &&
        current.mode === route.mode) return true;

    dialog.close();
    actionError = live
      ? 'This route changed. Review the latest details before trying again.'
      : 'Could not confirm the current route. Reconnect the gateway before trying again.';
    return false;
  }

  async function saveRoute() {
    if (!canManage || busy || action === 'remove') return;

    const hostname = domain.trim().toLowerCase();
    const ip = address.trim();
    const name = serviceName.trim() || hostname.split('.')[0];
    if (hostname.length > 253 || !hostname.includes('.') || !hostname.split('.').every(label => domainLabel.test(label))) {
      formError = 'Enter a DNS hostname, such as nextcloud.example.com.';
      return;
    }
    if (action !== 'edit' && status?.routes.some(route => route.domain.toLowerCase() === hostname)) {
      formError = 'This hostname already has a route. Open that route with Edit to change it.';
      return;
    }
    if (!isIpLiteral(ip)) {
      formError = 'Enter an IPv4 or IPv6 address without a port or brackets.';
      return;
    }
    if (port === undefined || !Number.isInteger(port) || port < 1 || port > 65535) {
      formError = 'Enter an upstream port between 1 and 65535.';
      return;
    }
    if (vmid === undefined || !Number.isInteger(vmid) || vmid < 100 || vmid > 999999999) {
      formError = 'Enter a VMID between 100 and 999999999.';
      return;
    }
    if (controlCharacter.test(name) || new TextEncoder().encode(name).length > 128) {
      formError = 'Use up to 128 bytes of text for the service name.';
      return;
    }

    const route: Route = {
      domain: hostname,
      target_ip: ip,
      target_port: port,
      service_name: name,
      vmid,
      mode: 'https',
      created_at: action === 'edit' ? original?.created_at : undefined,
    };
    formError = '';
    saving = true;
    try {
      if (action === 'edit' && original && !await stillCurrent(original)) return;
      await apiPost('/secureweb/routes', route, action === 'edit' ? {} : { 'X-Hostable-Create-Only': 'true' });
      if (!mounted) return;
      resetFilters();
      view = 'routes';
      notice = action === 'edit' ? 'Saved changes to ' + hostname + '.' : 'Registered ' + hostname + '.';
      dialog.close();
      await refresh();
    } catch (error) {
      if (mounted) formError = message(error);
    } finally {
      saving = false;
    }
  }

  async function removeRoute() {
    if (!canManage || busy || !original || action !== 'remove') return;
    formError = '';
    saving = true;
    try {
      if (!await stillCurrent(original)) return;
      await apiDelete('/secureweb/routes/' + encodeURIComponent(original.domain));
      if (!mounted) return;
      notice = 'Removed ' + original.domain + '.';
      dialog.close();
      await refresh();
    } catch (error) {
      if (mounted) formError = message(error);
    } finally {
      saving = false;
    }
  }

  onMount(() => {
    mounted = true;
    void refresh();
    return () => {
      mounted = false;
      loading?.abort();
    };
  });
</script>

<div class="gateway">
  <header class="page-head">
    <div>
      <h1>SecureWeb Gateway</h1>
      <p class="muted">Manage routes through the compatibility API. <a href="#workloads/apps">Install or check the native SecureWeb app</a>.</p>
    </div>
    <div class="actions">
      <button class="secondary" disabled={busy} on:click={refresh}>
        <Icon name="refresh" size={15} /> {loading ? 'Refreshing…' : 'Refresh'}
      </button>
      {#if canManage}
        <button class="primary" disabled={busy} on:click={() => openDialog('add')}>
          <Icon name="plus" size={16} /> Add route
        </button>
      {/if}
    </div>
  </header>

  <section class="panel overview" aria-label="Gateway connection">
    <dl>
      <div>
        <dt>Management API</dt>
        <dd class:connected={canManage} class:attention={!canManage && !loading} role="status">
          <span class="dot"></span>{connection}
        </dd>
      </div>
      {#if status?.gateway_url}
        <div><dt>Endpoint</dt><dd><code>{status.gateway_url}</code></dd></div>
      {/if}
      {#if status?.configured && status.routes_source !== 'unavailable'}
        <div><dt>{canManage ? 'Confirmed routes' : 'Cached routes'}</dt>
          <dd>{routes.length} <small>across {vmids.length} {vmids.length === 1 ? 'guest' : 'guests'}</small></dd>
        </div>
      {/if}
      {#if checkedAt}
        <div><dt>Last checked</dt><dd><time datetime={checkedAt.toISOString()}>{checkedAt.toLocaleTimeString()}</time></dd></div>
      {/if}
    </dl>
    {#if refreshError || (status?.problem && status.configured)}
      <div class="issue" role="alert">
        <Icon name="alert" size={16} />
        <span>{refreshError ? 'Could not refresh gateway status. ' + refreshError : status?.problem}</span>
        {#if view !== 'diagnostics'}
          <button class="link" on:click={() => view = 'diagnostics'}>Troubleshoot <Icon name="arrow" size={14} /></button>
        {/if}
      </div>
    {/if}
  </section>

  {#if status || refreshError}
    <nav aria-label="SecureWeb" class="tabs">
      {#if status?.configured}
        <button aria-pressed={view === 'routes'} on:click={() => view = 'routes'}>Routes</button>
      {/if}
      <button aria-pressed={view === 'diagnostics'} on:click={() => view = 'diagnostics'}>Diagnostics</button>
      <button aria-pressed={view === 'setup'} on:click={() => view = 'setup'}>Setup</button>
    </nav>
    {#if view === 'routes' && status?.configured}
      {#if actionError}<p class="issue" role="alert">{actionError}</p>{/if}
      {#if notice}<p class="notice" role="status"><Icon name="check" size={16} /> {notice}</p>{/if}
      {#if !canManage}
        <p class="muted stale">
          {routes.length ? 'Showing the last available routes.' : 'Live routes are unavailable.'}
          Refresh after reconnecting to make changes.
        </p>
      {/if}
      {#if routes.length}
        <section class="panel inventory" aria-label="Ingress routes">
          <div class="tools">
            <label class="search">
              <Icon name="search" size={16} />
              <input type="search" aria-label="Search routes" placeholder="Search routes, guests or IPs" bind:value={query} />
            </label>
            <select aria-label="Filter by guest" bind:value={guest}>
              <option value="">All guests</option>
              {#each vmids as id}
                <option value={String(id)}>{id}{guests.get(id)?.name ? ' · ' + guests.get(id)?.name : ''}</option>
              {/each}
            </select>
            <select aria-label="Sort routes" bind:value={order}>
              <option value="domain">By hostname</option>
              <option value="service">By service</option>
              <option value="guest">By guest ID</option>
            </select>
          </div>
          <div class="route columns" aria-hidden="true">
            <span>Public hostname</span><span>HTTP upstream</span><span>Guest</span>
            {#if canManage}<span>Actions</span>{/if}
          </div>
          <ul>
            {#each filtered as route (route.domain)}
              {@const target = guests.get(route.vmid)}
              <li class="route">
                <div>
                  {#if canManage}
                    <a href={'https://' + route.domain} target="_blank" rel="noopener noreferrer" title="Open HTTPS service">
                      {route.domain} <Icon name="external" size={13} />
                    </a>
                  {:else}
                    {route.domain}
                  {/if}
                  <small>{route.service_name}</small>
                </div>
                <code>{upstream(route)}</code>
                <div>
                  {#if target}
                    <a class="guest" href={'#lxc/' + route.vmid}>{target.type === 'lxc' ? 'CT' : 'VM'} {route.vmid}
                      <Icon name="chevron" size={13} />
                    </a>
                    <small>{target.name}</small>
                  {:else}
                    VMID {route.vmid}
                  {/if}
                </div>
                {#if canManage}
                  <div class="actions">
                    <button disabled={busy} aria-label={'Edit ' + route.domain} on:click={() => openDialog('edit', route)}>Edit</button>
                    <button disabled={busy} aria-label={'Duplicate ' + route.domain} title="Duplicate with a new hostname" on:click={() => openDialog('duplicate', route)}>
                      <Icon name="copy" size={15} />
                    </button>
                    <button class="remove" disabled={busy} aria-label={'Remove ' + route.domain} title="Remove route" on:click={() => openDialog('remove', route)}>
                      <Icon name="trash" size={15} />
                    </button>
                  </div>
                {/if}
              </li>
            {:else}
              <li class="empty">
                No matching routes.
                <button class="link" on:click={resetFilters}>Clear filters</button>
              </li>
            {/each}
          </ul>
          <div class="result-count" aria-live="polite">{filtered.length} of {routes.length} {routes.length === 1 ? 'route' : 'routes'}</div>
        </section>
      {:else if canManage}
        <section class="panel empty">
          <Icon name="network" size={24} />
          <h2>No ingress routes yet</h2>
          <p class="muted">Add a route for an existing service or select SecureWeb when you <a href="#converter">deploy a container</a>.</p>
        </section>
      {/if}
    {:else}
      <GatewayHelp setup={view === 'setup'} />
    {/if}
  {/if}

  <dialog
    bind:this={dialog}
    aria-labelledby="route-editor-title"
    on:cancel={event => { if (saving) event.preventDefault(); }}
  >
    <form on:submit|preventDefault={() => action === 'remove' ? removeRoute() : saveRoute()}>
      {#if action === 'remove' && original}
        <h2 id="route-editor-title">Remove this route?</h2>
        <p>SecureWeb will stop forwarding <strong>{original.domain}</strong> to <code>{upstream(original)}</code>.
          The guest and DNS record will stay in place.</p>
      {:else}
        <h2 id="route-editor-title">
          {action === 'edit' ? 'Edit ingress route' : action === 'duplicate' ? 'Duplicate ingress route' : 'Add ingress route'}
        </h2>
        <p class="muted">{action === 'duplicate'
          ? 'Give this service a new hostname. The original route will stay in place.'
          : 'Use an HTTP service the gateway can reach. Configure public DNS and TLS at your edge.'}</p>
        <fieldset disabled={saving}>
          <label class="wide">
            Public hostname
            <input type="text" bind:value={domain} readonly={action === 'edit'} maxlength="253" autocomplete="off" spellcheck="false" placeholder="nextcloud.example.com" required />
          </label>
          <label>
            Service name (optional)
            <input type="text" bind:value={serviceName} maxlength="128" placeholder={domain.split('.')[0] || 'Service'} />
          </label>
          <label>
            Guest VMID
            <input type="number" list="secureweb-guests" bind:value={vmid} min="100" max="999999999" step="1" required />
            <datalist id="secureweb-guests">
              {#each $stats?.guests ?? [] as item}
                {#if !item.template}<option value={item.vmid} label={item.name}></option>{/if}
              {/each}
            </datalist>
          </label>
          <label>
            Upstream IP address
            <input type="text" bind:value={address} maxlength="45" autocomplete="off" spellcheck="false" placeholder="192.168.1.20" required />
          </label>
          <label>
            HTTP port
            <input type="number" bind:value={port} min="1" max="65535" step="1" required />
          </label>
        </fieldset>
        {#if selectedGuest}
          <p class="target" class:attention={selectedGuest.status !== 'running'}>
            <Icon name="server" size={16} /> {selectedGuest.name} · {selectedGuest.status}
          </p>
        {/if}
        {#if action === 'edit' && original && (original.target_ip !== address.trim() || original.target_port !== port || original.vmid !== vmid)}
          <p class="attention">Saving redirects traffic from {upstream(original)} on guest {original.vmid} to the new target.</p>
        {/if}
      {/if}
      {#if formError}<p class="issue" role="alert">{formError}</p>{/if}
      <footer class="actions">
        <button type="button" class="secondary" disabled={saving} on:click={() => dialog.close()}>Cancel</button>
        {#if action === 'remove'}
          <button type="submit" class="remove" disabled={saving || !canManage}>{saving ? 'Removing…' : 'Remove route'}</button>
        {:else}
          <button type="submit" class="primary" disabled={saving || !canManage}>
            {saving ? 'Saving…' : action === 'edit' ? 'Save changes' : 'Register route'}
          </button>
        {/if}
      </footer>
    </form>
  </dialog>
</div>

<style>
  .gateway { container-type: inline-size; overflow-wrap: anywhere; }
  .page-head p { margin-top: 4px; }
  .actions, .target, .issue, .notice, .tabs, .tools, dd {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .actions, .issue { flex-wrap: wrap; }
  .overview { padding: 0; overflow: hidden; }
  dl { display: flex; flex-wrap: wrap; gap: 18px 32px; padding: 18px 20px; margin: 0; }
  dl > div { min-width: 0; }
  dl > div:last-child { margin-left: auto; }
  dt, small, .columns, .result-count { font-size: 12px; color: var(--muted); font-weight: 450; }
  dd { margin: 5px 0 0; font-weight: 550; font-variant-numeric: tabular-nums; }
  code { font-size: 13px; }
  .connected, .notice, .target, a, button.link { color: var(--accent); }
  .attention, .issue { color: var(--warn); }
  .dot { width: 7px; height: 7px; border-radius: 50%; background: currentColor; }
  .issue, .notice, .stale { margin: 0 0 16px; }
  .issue { padding: 12px 16px; background: color-mix(in srgb, var(--warn) 7%, transparent); border-radius: 7px; }
  .issue span { flex: 1 1 190px; }
  .overview .issue { margin: 0; border-top: 1px solid var(--line); border-radius: 0; }
  .tabs { border-bottom: 1px solid var(--line); gap: 22px; margin: 10px 0 20px; }
  .tabs button, button.link {
    padding: 0;
    background: none;
    border: 0;
    border-radius: 0;
    min-height: 0;
  }
  .tabs button {
    color: var(--muted);
    border-bottom: 2px solid transparent;
    padding: 12px 1px;
    margin-bottom: -1px;
  }
  .tabs button:hover, button.link:hover { color: var(--text); }
  .tabs [aria-pressed="true"] { color: var(--accent); border-color: var(--accent); }
  .inventory { padding: 0; overflow: hidden; }
  .tools { padding: 14px 16px; }
  .search { display: flex; align-items: center; position: relative; min-width: 0; flex: 1; }
  .search :global(svg) { position: absolute; left: 11px; pointer-events: none; color: var(--muted); }
  .search input { width: 100%; padding-left: 34px; }
  .tools select { width: auto; max-width: 25%; }
  ul { margin: 0; padding: 0; list-style: none; }
  .route {
    display: grid;
    grid-template-columns: minmax(0, 1.6fr) minmax(0, 1.25fr) minmax(0, 1fr) 132px;
    gap: 12px;
    align-items: center;
    padding: 13px 18px;
    border-top: 1px solid var(--line);
  }
  .columns { padding-block: 9px; background: var(--raised); }
  .columns span:nth-child(4) { text-align: right; }
  li.route:hover { background: color-mix(in srgb, var(--raised) 65%, transparent); }
  li small { display: block; margin-top: 3px; }
  a { text-decoration: none; }
  a.guest { color: var(--text); }
  a:hover { text-decoration: underline; }
  li .actions { justify-content: end; gap: 6px; }
  li button { min-height: 32px; min-width: 32px; padding: 6px 8px; }
  .remove { color: var(--danger); }
  button.remove:hover, footer button.remove {
    border-color: color-mix(in srgb, var(--danger) 40%, transparent);
    background: color-mix(in srgb, var(--danger) 10%, transparent);
  }
  .result-count { border-top: 1px solid var(--line); padding: 10px 18px; }
  .empty { padding: 36px 16px; display: grid; justify-items: center; gap: 8px; text-align: center; }
  dialog {
    width: min(490px, calc(100% - 28px));
    max-height: calc(100% - 28px);
    margin: auto;
    padding: 22px;
    border: 1px solid var(--line);
    border-radius: 12px;
    background: var(--panel);
    color: var(--text);
    overflow-y: auto;
  }
  dialog::backdrop { background: rgb(0 0 0 / .66); }
  dialog p { margin: 8px 0 0; }
  dialog .issue { margin: 14px 0 0; }
  fieldset {
    display: grid;
    grid-template-columns: minmax(0, 1.6fr) minmax(0, 1fr);
    min-width: 0;
    gap: 14px;
    padding: 0;
    margin: 18px 0 0;
    border: none;
  }
  fieldset label { display: grid; gap: 6px; grid-template-columns: minmax(0, 1fr); }
  fieldset input:read-only { color: var(--muted); }
  .wide { grid-column: 1 / -1; }
  footer { margin-top: 22px; justify-content: end; }
  @container (max-width: 670px) {
    dl { padding: 16px; gap: 16px; }
    dl > div { flex: 1 1 40%; }
    .tools { display: grid; grid-template-columns: repeat(2,minmax(0,1fr)); }
    .search { grid-column: 1/-1; }
    .tools select { max-width: 100%; }
    .columns { display: none; }
    li.route { grid-template-columns: minmax(0,1fr) auto; gap: 8px; }
    li.route code { grid-row: 2; grid-column: 1/-1; }
    li .actions { grid-column: 1/-1; justify-content: start; margin-top: 4px; }
    li .actions button { min-width: 40px; min-height: 38px; }
  }
  @media (max-width: 520px) {
    dialog { padding: 18px; }
    fieldset { grid-template-columns: minmax(0, 1fr); gap: 10px; }
    .tabs { gap: 14px; }
  }
</style>
