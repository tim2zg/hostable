<script lang="ts">
  import { createEventDispatcher } from 'svelte';
  import { setAccess } from './access';
  import Icon from './Icon.svelte';
  const dispatch = createEventDispatcher();
  let token = '';
  let busy = false;
  let error = '';

  async function login() {
    if (busy || !token.trim()) return;
    busy = true;
    error = '';
    const credential = token.trim();
    try {
      const res = await fetch('/api/verify', {headers:{Authorization: 'Bearer ' + credential}});
      if (!res.ok) {
        error = res.status === 401 ? 'Check your Hostable token and try again.' : 'Hostable could not verify your token.';
        return;
      }
      setAccess(await res.json());
      localStorage.setItem('hostable_token',credential);
      dispatch('login');
    } catch {
      error = 'Unable to reach Hostable. Check the connection and try again.';
    } finally { busy = false; }
  }
</script>

<div class="login">
  <form class="panel" on:submit|preventDefault={login}>
    <div><img src="/favicon.svg" width="32" height="32" alt="" /> Hostable</div>
    <h1>Sign in</h1>
    <p>Use your Hostable access token to open this dashboard.</p>
    <label for="token">API token</label>
    <input id="token" name="token" type="password" autocomplete="current-password" placeholder="hst_…" bind:value={token} disabled={busy} />
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <button class="primary" disabled={busy || !token.trim()}>{busy ? 'Verifying…' : 'Sign in'} <Icon name="arrow" /></button>
  </form>
</div>

<style>
  .login { min-height: 100dvh; display: grid; place-items: center; padding: 18px }
  form { width: min(400px,100%); padding: clamp(20px,6vw,36px) }
  form div { display: flex; align-items: center; gap: 10px; font-size: 21px; font-weight: 650; letter-spacing: -.04em; margin-bottom: 36px }
  label { display: block; margin: 24px 0 6px }
  button, input { width: 100%; min-height: 41px }
  button { margin-top: 20px }
  .error { margin-top: 8px }
</style>
