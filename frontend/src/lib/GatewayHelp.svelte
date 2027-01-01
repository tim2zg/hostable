<script lang="ts">
  import Icon from './Icon.svelte';

  export let setup = false;
  const init = 'python3 scripts/secureweb.py init --directory ~/.config/hostable-secureweb --allow-target 10.20.30.0/24';
  const doctor = 'python3 scripts/secureweb.py doctor --directory ~/.config/hostable-secureweb';
  const demo = 'python3 scripts/secureweb.py demo --secureweb ../secureWeb';
  let copied = '';
  let failure = '';

  async function copy(command: string) {
    copied = failure = '';
    try {
      await navigator.clipboard.writeText(command);
      copied = command;
    } catch {
      failure = command;
    }
  }
</script>

{#snippet command(value: string, label: string)}
  <div class="command">
    <code>{value}</code>
    <button type="button" class="secondary" aria-label={'Copy ' + label} on:click={() => copy(value)}>
      <Icon name={copied === value ? 'check' : 'copy'} size={15} />
      <span aria-live="polite">{copied === value ? 'Copied' : 'Copy'}</span>
    </button>
  </div>
  {#if failure === value}
    <p class="muted" role="status">Clipboard unavailable. Select and copy the command above.</p>
  {/if}
{/snippet}

{#if setup}
  <section class="panel" aria-labelledby="setup-title">
    <h2 id="setup-title">Set up ingress</h2>
    <div class="diagram" aria-label="How a request reaches your service">
      <div><Icon name="lock" size={19} /><span>Public HTTPS<small>Your TLS edge</small></span></div>
      <span class="arrow"><Icon name="arrow" size={15} /></span>
      <div><Icon name="shield" size={19} /><span>SecureWeb<small>Hostname routing</small></span></div>
      <span class="arrow"><Icon name="arrow" size={15} /></span>
      <div><Icon name="server" size={19} /><span>Guest<small>Private HTTP</small></span></div>
    </div>
    <ol>
      <li>
        <strong>Choose which guests to expose</strong>
        <p>Run this in the Hostable checkout on the gateway host. Replace the example subnet with your guest network or a single guest’s /32 address.</p>
        {@render command(init, 'setup command')}
      </li>
      <li>
        <strong>Connect the two services</strong>
        <p>Load <code>gateway.env</code> for SecureWeb and <code>hostable.env</code> for Hostable. Restart both and refresh this page. Keep management port <code>4181</code> on loopback.</p>
      </li>
      <li>
        <strong>Publish a hostname</strong>
        <p>Add the route here. Point its DNS at your TLS edge and forward traffic to the gateway on port <code>4180</code>, preserving the <code>Host</code> header.</p>
      </li>
    </ol>
    <details>
      <summary>Try a local demo</summary>
      <p>Run from the Hostable checkout with SecureWeb checked out alongside it. The demo uses a disposable Proxmox fixture.</p>
      {@render command(demo, 'demo command')}
    </details>
  </section>
{:else}
  <section class="panel" aria-labelledby="check-title">
    <h2 id="check-title">Check a local gateway installation</h2>
    <p>From the Hostable checkout, run this as the configuration owner. Use the directory from setup to check permissions, listeners and registered routes.</p>
    {@render command(doctor, 'diagnostics command')}
    <div class="problems">
      <details>
        <summary>Management API unavailable</summary>
        <p>Check that SecureWeb is running and <code>SECUREWEB_GATEWAY_URL</code> points to its control listener, normally <code>http://127.0.0.1:4181</code>. Check TLS trust for a remote gateway.</p>
      </details>
      <details>
        <summary>Authentication or permissions error</summary>
        <p>Both services need access to the same control token. Check ownership and mode 600 for <code>SECUREWEB_GATEWAY_TOKEN_FILE</code>, then restart the services after changes.</p>
      </details>
      <details>
        <summary>Gateway rejects a route</summary>
        <p>Check the guest ID, HTTP port and hostname. The upstream address must be in <code>SECUREWEB_HOSTABLE_ALLOWED_TARGETS</code>.</p>
      </details>
      <details>
        <summary>Public hostname fails to load</summary>
        <p>Check DNS and the certificate from an external client. For a 404, check the forwarded <code>Host</code> header. For a 502, verify the guest’s HTTP port is reachable from the gateway.</p>
      </details>
    </div>
  </section>
{/if}

<style>
  .panel { padding: 20px; }
  .diagram, .diagram div, .command { display: flex; gap: 12px; align-items: center; }
  .diagram {
    margin: 18px 0 22px;
    border-radius: 8px;
    padding: 16px 20px;
    background: var(--raised);
    justify-content: space-between;
  }
  .diagram div { color: var(--accent); font-weight: 550; }
  .diagram span { color: var(--text); }
  .diagram .arrow, small, p { color: var(--muted); }
  small { display: block; font-size: 12px; font-weight: 400; margin-top: 2px; }
  ol { padding-left: 20px; margin: 0 0 18px; }
  li { padding-left: 6px; }
  li::marker { color: var(--accent); font-weight: 600; }
  li + li { margin-top: 15px; }
  strong { font-weight: 580; }
  p { margin: 5px 0 0; line-height: 1.55; max-width: 92ch; }
  code { color: var(--text); font-size: 13px; overflow-wrap: anywhere; }
  .command {
    margin-top: 12px;
    border: 1px solid var(--line);
    background: var(--bg);
    justify-content: space-between;
    border-radius: 7px;
    padding: 9px 10px 9px 14px;
  }
  .command button { font-size: 12px; flex: none; }
  .command code { user-select: all; }
  .problems { margin-top: 22px; }
  details { padding: 13px 0; border-top: 1px solid var(--line); }
  details:last-child { padding-bottom: 0; }
  summary { cursor: pointer; font-weight: 550; }
  summary::marker { color: var(--muted); }
  @container (max-width: 580px) {
    .panel { padding: 15px; }
    .diagram { padding: 13px 15px; flex-direction: column; align-items: start; gap: 4px; }
    .diagram .arrow { transform: rotate(90deg); }
    .command { flex-wrap: wrap; }
  }
</style>
