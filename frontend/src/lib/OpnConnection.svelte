<script lang="ts">
  import { onDestroy } from 'svelte';
  import { apiPost, ApiError } from './api';
  import Icon from './Icon.svelte';
  import type { Snapshot } from './OpnDashboard.svelte';

  export let replace: boolean;
  export let origin: string;
  export let httpOrigin: string;
  export let submitting = false;
  export let onConnected: (value: Snapshot) => void;
  export let onCancel: () => void;

  const secure = location.protocol === 'https:' ||
    (location.protocol === 'http:' && ['127.0.0.1','localhost','[::1]'].includes(location.hostname));
  const limit = 32768;
  let url = origin;
  let acknowledged = false;
  $: http = httpOrigin.startsWith('http://') && url.trim().replace(/\/$/, '') === httpOrigin;
  function changeAddress(value: string) {
    invalidate();
    acknowledged = false;
    url = value;
    if (value.trim().replace(/\/$/, '') === httpOrigin && httpOrigin) {
      certificate = '';
      allowUpdates = false;
    }
  }
  let key = '', secret = '', certificate = '';
  let allowUpdates = false, confirmed = false, imported = false;
  let error = '', checking = false, saving = false;
  let tested: Snapshot | undefined;
  let keyPicker: HTMLInputElement;
  let caPicker: HTMLInputElement;
  let disposed = false;

  function invalidate() {
    tested = undefined;
    error = '';
    confirmed = false;
  }
  function clearSecrets() {
    key = '';
    secret = '';
    certificate = '';
    imported = false;
  }
  onDestroy(() => { disposed = true; clearSecrets(); });

  function validPair(id: string, value: string) {
    return /^[!-~]{1,1024}$/.test(id) && !id.includes(':') && /^[!-~]{1,1024}$/.test(value);
  }
  function validCertificate(value: string) {
    if (value.length > limit) return false;
    const lines = value.split(/\r?\n/);
    if (lines.shift() !== '-----BEGIN CERTIFICATE-----' || lines.pop() !== '-----END CERTIFICATE-----') return false;
    return /^[a-zA-Z0-9+/]+={0,2}$/.test(lines.join('').replace(/[ \t]/g, ''));
  }
  // Parse only the key and secret. Preserve '=' padding and never send the file itself.
  function parseCredentials(text: string) {
    const items = new Map<string,string>();
    for (const line of text.split(/\r?\n/)) {
      const split = line.indexOf('=');
      if (split < 0) continue;
      const name = line.slice(0, split).trim();
      if (name !== 'key' && name !== 'secret') continue;
      if (items.has(name)) return false;
      items.set(name, line.slice(split + 1).trim());
    }
    const id = items.get('key') || '';
    const value = items.get('secret') || '';
    if (!validPair(id, value)) return false;
    key = id;
    secret = value;
    return true;
  }
  async function readFile(picker: HTMLInputElement, credentials: boolean) {
    const file = picker.files?.[0];
    picker.value = '';
    if (!file || submitting) return;
    submitting = true;
    invalidate();
    try {
      if (credentials) {
        key = secret = '';
        imported = false;
      } else {
        certificate = '';
      }
      if (file.size > limit) {
        error = 'Choose a file of 32 KiB or less.';
        return;
      }
      const text = (await file.text()).trim();
      if (disposed) return;
      if (credentials) {
        imported = parseCredentials(text);
        if (!imported) error = 'Choose the OPNsense API download with one key= line and one secret= line.';
      } else if (validCertificate(text)) {
        certificate = text;
      } else {
        error = 'Choose a single public CA certificate in PEM format. Keep private keys on the firewall.';
      }
    } catch {
      error = 'Unable to read the selected file. Try again or enter the values manually.';
    } finally {
      submitting = false;
    }
  }

  function firewallURL(input: string) {
    if (!/^https:\/\/[^/?#@\\\s]+\/?$/i.test(input) || input.length > 2048) return '';
    try {
      const endpoint = new URL(input);
      if (endpoint.port === '0' || endpoint.hostname === 'localhost') return '';
      return endpoint.origin;
    } catch { return ''; }
  }

  async function submit(save: boolean) {
    if (!secure || submitting || (save && (!tested || (replace && !confirmed)))) return;
    const address = http ? httpOrigin : firewallURL(url.trim());
    const ca = http ? '' : certificate.trim();
    invalidate();
    if (http && !acknowledged) {
      error = 'Acknowledge the risks of unencrypted HTTP before testing.';
      return;
    }
    if (!address) {
      error = 'Enter the firewall’s HTTPS address and optional port without a path, credentials or query.';
      return;
    }
    if (!validPair(key.trim(), secret.trim())) {
      error = 'Enter the API key and secret from OPNsense without spaces.';
      return;
    }
    if (ca && !validCertificate(ca)) {
      error = 'Use one public CA certificate in PEM format. Keep private keys on the firewall.';
      return;
    }
    checking = !save;
    saving = save;
    submitting = true;
    try {
      const result: Snapshot = await apiPost('/opnsense/connection' + (save ? '' : '/test'), {
        url: address,
        key: key.trim(),
        secret: secret.trim(),
        ...(ca ? { ca_pem: ca } : {}),
        ...(http ? { allow_http: true } : {}),
        allow_updates: !http && allowUpdates,
        replace
      });
      if (disposed) return;
      if (!result?.configured || !Array.isArray(result.missing) || !Array.isArray(result.gateways)) {
        error = 'The manager could not verify the firewall. Refresh and try again.';
      } else if (save) {
        clearSecrets();
        onConnected(result);
      } else {
        tested = result;
      }
    } catch (e) {
      // Never show a raw transport response or any submitted credential.
      if (e instanceof ApiError && !e.message.includes(key.trim()) && !e.message.includes(secret.trim()) &&
          !e.message.includes('-----BEGIN') && !/[<>{}\n]/.test(e.message) && e.message.length < 300) {
        error = e.message;
      } else {
        error = 'Unable to confirm the connection. Check the address, certificate and API permissions, then test again.';
      }
    } finally {
      checking = saving = submitting = false;
    }
  }
</script>

<div class="setup">
  <div class="panel">
    <div class="intro-row">
      <span class="shield"><Icon name="shield" size={21}/></span>
      <div>
        <h2>{replace ? 'Replace firewall connection' : 'Connect a firewall'}</h2>
        <p>{replace ? 'Enter fresh credentials. Saving replaces the existing settings.' : 'Monitor uptime, memory, gateways and firmware from Hostable.'}</p>
      </div>
    </div>

    {#if !secure}
      <p class="error" role="alert">Open Hostable over HTTPS before entering firewall credentials.</p>
    {:else}
      <form on:submit|preventDefault={() => submit(false)} autocomplete="off" novalidate>
        <fieldset disabled={submitting}>
          <label for="opn-url">Firewall URL</label>
          <input id="opn-url" type="url" placeholder="https://firewall.lan" spellcheck="false"
            autocapitalize="none" value={url} on:input={e => changeAddress(e.currentTarget.value)} maxlength="2048" required aria-describedby="opn-url-help"/>
          {#if http}
            <div class="notice risk">
              <strong>Unencrypted HTTP · Monitoring only</strong>
              <p id="opn-url-help" role="alert">Anyone who intercepts LAN traffic between Hostable and this firewall can read the API key, secret and monitoring data. Use a dedicated read-only API key. Firmware checks and installation require HTTPS.</p>
              <label>
                <input type="checkbox" bind:checked={acknowledged} on:change={invalidate}/>
                I accept the risk of unencrypted HTTP for this firewall
              </label>
              <button type="button" on:click={() => changeAddress(httpOrigin.replace('http:', 'https:'))}>Use HTTPS</button>
            </div>
          {:else}
            <p id="opn-url-help">Use HTTPS with a private IP or LAN hostname that matches the firewall certificate.</p>
            {#if httpOrigin}
              <button class="http-option" type="button" on:click={() => changeAddress(httpOrigin)}>Use {httpOrigin} for monitoring only</button>
            {/if}
          {/if}

          <div class="row">
            <h3>API credentials</h3>
            <input type="file" hidden bind:this={keyPicker} aria-label="OPNsense key file"
              on:change={() => readFile(keyPicker, true)} />
            <button type="button" on:click={() => keyPicker.click()}><Icon name="copy" size={14}/> Import key file</button>
          </div>
          <div class="pair">
            <label>API key
              <input type="password" autocomplete="off" placeholder="Enter API key" required
                bind:value={key} on:input={() => { imported = false; invalidate(); }} />
            </label>
            <label>API secret
              <input type="password" autocomplete="off" placeholder="Enter API secret" required
                bind:value={secret} on:input={() => { imported = false; invalidate(); }} />
            </label>
          </div>
          {#if imported}<p class="success" role="status"><Icon name="check" size={14}/> Key file imported.</p>{/if}
          <details class="help">
            <summary>How to get an API key</summary>
            <p>In OPNsense, go to <strong>System → Access → Users</strong>. Edit a dedicated user and add an API key under <strong>API keys</strong>. Save the one-time download and import it above.</p>
            <p>Grant only the permissions required for the views you use.
              <a href="https://docs.opnsense.org/development/how-tos/api.html" target="_blank" rel="noreferrer">OPNsense API guide ↗</a></p>
          </details>

          {#if !http}
          <details class="ca">
            <summary>Private CA certificate <span>{certificate ? 'Added' : 'Optional'}</span></summary>
            <p>For an internal issuer, add its public certificate. Hostable always verifies HTTPS. Never paste a private key.</p>
            <input type="file" hidden bind:this={caPicker} aria-label="CA certificate file"
              on:change={()=>readFile(caPicker, false)} />
            <div class="row">
              <button type="button" on:click={()=>caPicker.click()}>Choose PEM file</button>
              {#if certificate}
                <button type="button" on:click={()=>{ certificate=''; invalidate(); }}>Clear certificate</button>
              {/if}
            </div>
            <textarea aria-label="Public CA certificate" placeholder="-----BEGIN CERTIFICATE-----"
              bind:value={certificate} on:input={invalidate} spellcheck="false" rows="4"></textarea>
          </details>

          <div class="policy">
            <label>
              <input type="checkbox" bind:checked={allowUpdates} on:change={invalidate}/>
              Allow firmware installation
            </label>
            <p>{allowUpdates ? 'Each firmware installation requires separate confirmation and may reboot the firewall.' : 'Monitoring only. Hostable cannot install firmware.'}</p>
          </div>
          {/if}
        </fieldset>

        {#if error}<p class="error notice" role="alert">{error}</p>{/if}
        {#if tested}
          <div class="notice result" role="status">
            <strong><Icon name="check" size={16}/> Connection verified</strong>
            <p>{tested.name || tested.origin} {tested.version ? '· ' + tested.version : ''}</p>
            {#if tested.missing.length}<p class="warn">Unavailable — {tested.missing.join(', ')}. Check the API account permissions.</p>{/if}
          </div>
          {#if replace}
            <label class="confirm">
              <input type="checkbox" bind:checked={confirmed}/> Replace the saved connection with these settings
            </label>
          {/if}
        {/if}

        <div class="footer">
          <p><Icon name="lock" size={14}/> Credentials are saved only on the Hostable manager.</p>
          <div class="buttons">
            {#if replace}<button type="button" disabled={submitting} on:click={onCancel}>Cancel</button>{/if}
            <button type="submit" class:primary={!tested && !saving} disabled={submitting || (http && !acknowledged)}>
              {checking ? 'Testing…' : 'Test connection'}
            </button>
            <button type="button" class:primary={!!tested || saving} on:click={() => submit(true)}
              disabled={submitting || !tested || (replace && !confirmed) || (http && !acknowledged)}>
              {saving ? 'Saving…' : 'Save connection'}
            </button>
          </div>
        </div>
      </form>
    {/if}
  </div>
</div>

<style>
  .setup { max-width: 860px; container-type: inline-size }
  .setup .panel { margin-top: 0 }
  .panel { padding: clamp(16px,3cqw,26px) }
  .intro-row, .row, .buttons, .footer { display: flex; align-items: center; gap: 12px }
  .intro-row { border-bottom: 1px solid var(--line); margin-bottom: 20px; padding-bottom: 18px }
  .shield { color: var(--accent); width: 40px; height: 40px; flex: none; display: grid; place-items: center; border-radius: 9px; background: #1e352e }
  p { font-size: 13px; color: var(--muted); margin-top: 5px; line-height: 1.55; overflow-wrap: anywhere }
  fieldset { border: none; min-width: 0 }
  #opn-url { margin-top: 6px }
  input:not([type=checkbox]), textarea { width: 100% }
  input:not([type=checkbox]) { min-height: 39px }
  .row { justify-content: space-between; margin: 21px 0 10px; gap: 8px; flex-wrap: wrap }
  .row button { min-height: 31px; font-size: 12px; padding: 5px 10px }
  .pair { display: grid; grid-template-columns: repeat(2,minmax(0,1fr)); gap: 14px }
  .help { margin-top: 10px; font-size: 13px }
  .help summary { color: var(--accent) }
  .help p { max-width: 76ch }
  .ca { border-block: 1px solid var(--line); margin-block: 18px; padding-block: 16px }
  .ca summary { font-size: 13px; font-weight: 500; color: var(--text) }
  .ca summary span { color: var(--muted); font-size: 12px; margin-left: 6px; font-weight: 400 }
  .ca .row { margin-top: 12px }
  textarea { font-family: var(--mono); font-size: 13px; overflow-wrap: anywhere }
  .policy p { margin: 3px 0 0 23px }
  .confirm { margin-top: 14px }
  .notice { margin-top: 16px; border: 1px solid var(--line); border-radius: 8px; padding: 12px 14px; background: var(--bg); overflow-wrap: anywhere; font-size: 13px }
  .success, .result strong { color: var(--accent) }
  .error { color: var(--danger) }
  .warn { color: var(--warn) }
  .risk { border-color: var(--warn) }
  .risk strong { color: var(--warn) }
  .risk label, .risk button, .http-option { margin-top: 10px }
  .http-option { max-width: 100%; white-space: normal; overflow-wrap: anywhere; font-size: 12px }
  .footer { border-top: 1px solid var(--line); padding-top: 16px; margin-top: 19px; justify-content: space-between; flex-wrap: wrap }
  .footer p { margin: 0; font-size: 12px; display: flex; align-items: center; gap: 7px }
  .buttons { gap: 8px; flex-wrap: wrap }
  @container (max-width: 530px) {
    .pair { grid-template-columns: 1fr }
    .intro-row { align-items: start; gap: 10px }
    .shield { width: 34px; height: 34px }
    .buttons { width: 100% }
    .buttons button { flex: 1 0 auto; padding-inline: 9px; min-height: 39px }
    .footer { gap: 15px }
  }
</style>
