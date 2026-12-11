<script lang="ts">
  import { onMount } from 'svelte';
  import { apiGet, apiPost, apiDelete } from './api';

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
  let editing: Route | null = null;
  let domain = '';
  let address = '';
  let port: number | undefined = 80;
  let vmid: number | undefined;
  let serviceName = '';
  let formError = '';
  let saving = false;
  let removingDomain = '';

  $: canManage = status?.connected === true && status.routes_source === 'live' && !refreshError;
  $: busy = loading !== null || saving || removingDomain !== '';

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
    if (loading) return;
    const controller = new AbortController();
    const timeout = window.setTimeout(() => controller.abort(), 20000);
    loading = controller;
    try {
      const snapshot: GatewayStatus = await apiGet('/secureweb/status', controller.signal);
      if (!mounted) return;
      if (!Array.isArray(snapshot.routes)) throw new Error('Hostable returned an invalid gateway status.');
      status = snapshot;
      checkedAt = new Date();
      refreshError = '';
    } catch (error) {
      if (mounted) refreshError = controller.signal.aborted ? 'The status check timed out.' : message(error);
    } finally {
      window.clearTimeout(timeout);
      loading = null;
    }
  }

  function openRouteEditor(route: Route | null) {
    if (!canManage || busy) return;
    editing = route;
    domain = route?.domain ?? '';
    address = route?.target_ip ?? '';
    port = route?.target_port ?? 80;
    vmid = route?.vmid;
    serviceName = route?.service_name ?? '';
    formError = '';
    actionError = '';
    notice = '';
    dialog.showModal();
  }

  async function saveRoute() {
    if (!canManage || busy) return;

    const hostname = domain.trim().toLowerCase();
    const ip = address.trim();
    const name = serviceName.trim() || hostname.split('.')[0];
    if (hostname.length > 253 || !hostname.split('.').every(label => domainLabel.test(label))) {
      formError = 'Enter a DNS hostname, such as nextcloud.example.com.';
      return;
    }
    if (!editing && status?.routes.some(route => route.domain.toLowerCase() === hostname)) {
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
      created_at: editing?.created_at,
    };
    formError = '';
    saving = true;
    try {
      await apiPost('/secureweb/routes', route);
      if (!mounted) return;
      notice = editing ? 'Saved changes to ' + hostname + '.' : 'Registered ' + hostname + '.';
      saving = false;
      dialog.close();
      await refresh();
    } catch (error) {
      if (mounted) formError = message(error);
    } finally {
      saving = false;
    }
  }

  async function removeRoute(route: Route) {
    if (!canManage || busy || !window.confirm('Remove the ingress route for ' + route.domain + '?')) return;
    removingDomain = route.domain;
    actionError = '';
    notice = '';
    try {
      await apiDelete('/secureweb/routes/' + encodeURIComponent(route.domain));
      if (!mounted) return;
      notice = 'Removed ' + route.domain + '.';
      await refresh();
    } catch (error) {
      if (mounted) actionError = message(error);
    } finally {
      removingDomain = '';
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

<div class="platform gateway">
  <header class="section-heading">
    <div>
      <h1>SecureWeb Gateway</h1>
      <p class="muted">Manage HTTPS ingress for your applications.</p>
    </div>
    <button type="button" class="secondary" disabled={busy} on:click={refresh}>{loading ? 'Refreshing…' : 'Refresh'}</button>
  </header>

  <section class="panel connection" aria-labelledby="gateway-connection">
    <h2 id="gateway-connection">Gateway connection</h2>
    {#if refreshError}
      <p class="error" role="status">Could not refresh gateway status. {refreshError}</p>
    {/if}
    {#if status}
      <dl>
        <div>
          <dt>Status</dt>
          <dd class:online={canManage} class:attention={!canManage}>
            {refreshError ? 'Status unknown' : !status.configured ? 'Setup required' : status.connected ? 'Connected' : 'Disconnected'}
          </dd>
        </div>
        {#if status.gateway_url}
          <div><dt>Management endpoint</dt><dd><code>{status.gateway_url}</code></dd></div>
        {/if}
        {#if canManage}
          <div><dt>Confirmed routes</dt><dd>{status.routes.length}</dd></div>
        {/if}
      </dl>
      {#if status.problem && status.configured && !refreshError}
        <p class="error" role="status">{status.problem}</p>
        {#if !status.connected}
          <details>
            <summary>Check a local gateway installation</summary>
            <p>On the gateway host, run this from the Hostable checkout with the directory you used for setup.</p>
            <pre>python3 scripts/secureweb.py doctor --directory ~/.config/hostable-secureweb</pre>
          </details>
        {/if}
      {/if}
      {#if checkedAt}
        <p class="muted">Last checked <time datetime={checkedAt.toISOString()}>{checkedAt.toLocaleString()}</time></p>
      {/if}
    {:else if !refreshError}
      <p class="muted" role="status">Checking gateway connection…</p>
    {/if}
  </section>

  {#if status && !status.configured}
    <section class="panel setup" aria-labelledby="gateway-setup">
      <h2 id="gateway-setup">Set up ingress</h2>
      <ol>
        <li>From the Hostable checkout, generate the configuration for both services. Replace the example subnet with your guest network.
          <pre>python3 scripts/secureweb.py init --directory ~/.config/hostable-secureweb --allow-target 10.20.30.0/24</pre>
        </li>
        <li>Load <code>gateway.env</code> for SecureWeb and <code>hostable.env</code> for Hostable. The latter sets <code>SECUREWEB_GATEWAY_URL</code> and <code>SECUREWEB_GATEWAY_TOKEN_FILE</code>.</li>
        <li>Restart both services and refresh this page.</li>
      </ol>
      <details>
        <summary>Try a local demo</summary>
        <p class="muted">Run from the Hostable checkout with SecureWeb checked out alongside it.</p>
        <pre>python3 scripts/secureweb.py demo --secureweb ../secureWeb</pre>
      </details>
    </section>
  {:else if status?.configured}
    <section class="panel routes" aria-labelledby="gateway-routes">
      <header class="section-heading">
        <h2 id="gateway-routes">Ingress routes</h2>
        {#if canManage}
          <button type="button" disabled={busy} on:click={() => openRouteEditor(null)}>Add route</button>
        {/if}
      </header>

      {#if actionError}<p class="error" role="alert">{actionError}</p>{/if}
      {#if notice}<p class="notice" role="status">{notice}</p>{/if}

      {#if status.routes.length > 0}
        {#if !canManage}
          <p class="muted">Showing the last available routes. Refresh after the connection is restored to make changes.</p>
        {/if}
        <ul class="route-list">
          {#each status.routes as route (route.domain)}
            <li class="route">
              <div>
                <strong>{route.service_name}</strong>
                {#if canManage}
                  <a href={'https://' + route.domain} target="_blank" rel="noopener noreferrer">{route.domain}<span class="visually-hidden"> (opens in a new tab)</span></a>
                {:else}
                  <code>{route.domain}</code>
                {/if}
              </div>
              <div>
                <p><span class="muted">Upstream</span> <code>{upstream(route)}</code></p>
                <p class="muted">VMID {route.vmid} · {route.mode.toUpperCase()} ingress</p>
              </div>
              {#if canManage}
                <div class="route-actions">
                  <button type="button" class="secondary" disabled={busy} aria-label={'Edit ' + route.domain} on:click={() => openRouteEditor(route)}>Edit</button>
                  <button type="button" class="danger" disabled={busy} aria-label={'Remove ' + route.domain} on:click={() => removeRoute(route)}>{removingDomain === route.domain ? 'Removing…' : 'Remove'}</button>
                </div>
              {/if}
            </li>
          {/each}
        </ul>
      {:else if canManage}
        <p>No ingress routes yet.</p>
        <p class="muted">Add a route here, or select the SecureWeb gateway in the Deploy Wizard.</p>
      {:else}
        <p class="muted">Live routes are unavailable.</p>
      {/if}
    </section>
  {/if}

  <dialog
    bind:this={dialog}
    aria-labelledby="route-editor-title"
    on:cancel={event => { if (saving) event.preventDefault(); }}
  >
    <form on:submit|preventDefault={saveRoute}>
      <h2 id="route-editor-title">{editing ? 'Edit ingress route' : 'Add ingress route'}</h2>
      <p class="muted">Point a hostname at an HTTP service reachable by the gateway. Configure DNS and public HTTPS on its tunnel or reverse proxy.</p>
      <fieldset class="fields editor-fields" disabled={saving}>
        <label>
          Public hostname
          <input type="text" bind:value={domain} readonly={editing !== null} maxlength="253" autocomplete="off" spellcheck="false" placeholder="nextcloud.example.com" required />
        </label>
        <label>
          Upstream IP address
          <input type="text" bind:value={address} maxlength="45" autocomplete="off" spellcheck="false" placeholder="192.168.1.20" required />
        </label>
        <label>
          Upstream port
          <input type="number" bind:value={port} min="1" max="65535" step="1" required />
        </label>
        <label>
          Container VMID
          <input type="number" bind:value={vmid} min="100" max="999999999" step="1" required />
        </label>
        <label class="service-field">
          Service name (optional)
          <input type="text" bind:value={serviceName} maxlength="128" />
        </label>
      </fieldset>
      {#if formError}<p class="error" role="alert">{formError}</p>{/if}
      <footer class="dialog-actions">
        <button type="button" class="secondary" disabled={saving} on:click={() => dialog.close()}>Cancel</button>
        <button type="submit" disabled={saving || !canManage}>{saving ? 'Saving…' : editing ? 'Save changes' : 'Register route'}</button>
      </footer>
    </form>
  </dialog>
</div>

<style>
  .section-heading {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    flex-wrap: wrap;
    gap: .75rem;
  }

  .section-heading p, .routes > p, .setup details, .connection > p {
    margin-block: .5rem;
  }

  .gateway h2 {
    font-size: 1.2rem;
    font-weight: 600;
  }

  .gateway code {
    overflow-wrap: anywhere;
  }

  dl {
    display: flex;
    flex-wrap: wrap;
    gap: .75rem 2rem;
    margin-block: .75rem;
  }

  dl div {
    min-width: 0;
  }

  dt {
    color: var(--text-secondary);
    font-size: .875rem;
  }

  dd {
    margin-top: .15rem;
    font-weight: 500;
  }

  .online, .notice {
    color: #86efac;
  }

  .attention {
    color: #fde68a;
  }

  .setup ol {
    margin: .75rem 0 .75rem 1.25rem;
  }

  .setup li + li {
    margin-top: .45rem;
  }

  summary {
    cursor: pointer;
  }

  details p, pre {
    margin-top: .45rem;
  }

  .route-list {
    list-style: none;
    margin-top: .5rem;
  }

  .route {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) auto;
    align-items: center;
    gap: .75rem;
    padding-block: .85rem;
    border-top: 1px solid var(--surface-border);
  }

  .route a, .route > div:first-child code {
    display: block;
    overflow-wrap: anywhere;
  }

  .route a {
    color: var(--primary-color);
  }

  .route p + p {
    margin-top: .2rem;
  }

  .route-actions, .dialog-actions {
    display: flex;
    flex-wrap: wrap;
  }

  dialog {
    width: min(34rem, calc(100% - 2rem));
    max-height: calc(100% - 2rem);
    margin: auto;
    padding: 1.25rem;
    border: 1px solid var(--surface-border);
    border-radius: 12px;
    background: var(--bg-color);
    color: var(--text-primary);
  }

  dialog::backdrop {
    background: rgba(2, 6, 23, .78);
  }

  dialog p {
    margin-top: .5rem;
  }

  .gateway .editor-fields {
    grid-template-columns: repeat(2, minmax(0, 1fr));
    min-width: 0;
    margin-block: 1rem;
    border: 0;
  }

  dialog input:read-only {
    color: var(--text-secondary);
  }

  .service-field {
    grid-column: 1 / -1;
  }

  .dialog-actions {
    margin-top: .75rem;
    justify-content: flex-end;
  }

  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    clip-path: inset(50%);
    overflow: hidden;
  }

  @media (max-width: 720px) {
    .route, .gateway .editor-fields {
      grid-template-columns: minmax(0, 1fr);
    }

    .gateway .panel {
      padding: 1rem;
    }
  }
</style>
