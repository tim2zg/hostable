<script lang="ts">
  import {onMount} from 'svelte';
  import {apiGet,apiPost} from './api';

  import Icon from './Icon.svelte';

  type Package={name:string,old:string,new:string,reason:string};
  type Result={configured:boolean,origin:string,allow_http?:boolean,allow_updates:boolean,phase:string,checked_at:number,
    review:string|null,details:{state:string,version:string,target:string,reboot:boolean|null,
      download:string,packages:Package[]}|null};
  const phases:Record<string,string>={
    starting:'Request sent. Waiting for OPNsense…',
    running:'A firmware operation is running on OPNsense.',
    reboot:'OPNsense is rebooting. Reconnecting automatically…',
    finished:'The firmware operation ended. Check for updates again to verify the result.',
    unknown:'The result is uncertain. Verify the firmware log on OPNsense before retrying.'
  };
  const labels:Record<string,string>={none:'No updates reported',update:'Updates available',upgrade:'Major upgrade available',unchecked:'Check for updates to get a current result'};
  let state:Result|undefined, busy=false, error='', review='', typed='', submitted=false;
  $: details=state?.details;
  $: unencrypted=state?.allow_http || state?.origin?.startsWith('http://');
  $: tracking=!unencrypted && (['starting','running','reboot'].includes(state?.phase||'') || submitted);
  function clearReview(){review='';typed='';}
  async function request(action=''){
    if(busy || (action && unencrypted))return;
    busy=true;error='';
    if(action==='install')submitted=true;
    const path='/opnsense/firmware';
    try{
      const result:Result=action
        ?await apiPost(path+'/'+action,action==='install'?{review,confirmation:typed}:{})
        :await apiGet(path);
      state=result;
      submitted=false;
    }catch(e:any){error=e.message;}
    finally{clearReview();busy=false;}
  }
  onMount(()=>{
    void request();
    const timer=setInterval(()=>{if(tracking && !document.hidden)void request();},5000);
    return ()=>clearInterval(timer);
  });
</script>

<section class="panel firmware" aria-label="OPNsense firmware">
  <div class="heading">
    <Icon name="shield" size={19} />
    <h2>OPNsense firmware</h2>
    <a href="#opnsense">Dashboard <Icon name="arrow" size={14} /></a>
  </div>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if state?.configured===false}
    <p class="muted">Connect a firewall to see its installed version, available packages and reboot requirements.</p>
    <a class="setup" href="#opnsense">Set up OPNsense <Icon name="arrow" size={14} /></a>
  {:else if unencrypted}
    <p class="warn">HTTP monitoring only. Firmware checks and installations require HTTPS.</p>
    <a href="#opnsense">Replace the firewall connection <Icon name="arrow" size={14} /></a>
  {:else if state?.configured}
    <a href={state.origin+'ui/core/firmware'} target="_blank" rel="noreferrer">{state.origin} ↗</a>
    {#if state.phase!=='idle'}<p role="status">{phases[state.phase]}</p>{/if}
    {#if submitted}<p class="warn">Waiting for firewall status. Do not submit a second update.</p>{/if}
    {#if details}
      <p><strong>{details.version||'Version unavailable'}</strong>{#if details.target} → <strong>{details.target}</strong>{/if} · {labels[details.state]}</p>
      <p class="muted">{state.checked_at?'Last Hostable check '+new Date(state.checked_at*1000).toLocaleString():'Showing the last result from OPNsense.'}</p>
      {#if details.packages.length}
        <details>
          <summary>Review {details.packages.length} package changes{details.download?' · '+details.download:''}</summary>
          <div class="scroll"><table>
            <thead><tr><th>Package</th><th>Current</th><th>New</th></tr></thead>
            <tbody>{#each details.packages as pkg}
              <tr><td>{pkg.name}<br/><small>{pkg.reason}</small></td><td>{pkg.old||'—'}</td><td>{pkg.new||'—'}</td></tr>
            {/each}</tbody>
          </table></div>
        </details>
      {/if}
      {#if details.state==='upgrade'}
        <p class="warn">Complete this major upgrade in OPNsense. It may require multiple reboots.</p>
      {:else if details.state==='update'}
        <p class="warn">{details.reboot===true?'The firewall will reboot.':details.reboot===false?'No reboot is indicated.':'Reboot requirements are unknown.'} Network access may be interrupted.</p>
      {/if}
    {/if}
    {#if !state.allow_updates}
      <p class="muted">Installation is disabled. <a href="#opnsense">Edit the firewall connection</a> to allow manually confirmed updates.</p>
    {/if}
    {#if review && !error}
      <form on:submit|preventDefault={()=>request('install')}>
        <p>Back up the firewall configuration first. Confirm you have console access and a maintenance window.</p>
        <label>Type UPDATE to install on {state.origin}
          <input autocomplete="off" required pattern="UPDATE" bind:value={typed} disabled={busy}/>
        </label>
        <button type="submit" class="danger" disabled={busy||typed!=='UPDATE'}>Install firmware</button>
        <button type="button" class="secondary" disabled={busy} on:click={clearReview}>Cancel</button>
      </form>
    {:else}
      <button class="secondary" disabled={busy||tracking} on:click={()=>request('check')}>Check OPNsense for updates</button>
      {#if state.allow_updates && state.review && details?.state === 'update' && !error && !tracking}
        <button class="primary" disabled={busy} on:click={()=>review=state?.review||''}>Review installation</button>
      {/if}
    {/if}
    <p class="muted">Firewall updates always require manual approval.</p>
  {/if}
  {#if busy}<p role="status">Contacting OPNsense…</p>{/if}
  {#if error&&!busy}<button class="secondary" on:click={()=>request()}>Refresh firmware status</button>{/if}
</section>

<style>
  .firmware { margin: 0; padding: 20px 22px; min-width: 0; overflow-wrap: anywhere; }
  .heading, a { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; }
  .heading { margin-bottom: 16px; }
  h2 { margin: 0; font-size: 17px; font-weight: 600; letter-spacing: -.02em; }
  .heading a { margin-left: auto; }
  a, summary { font-size: 13px; color: var(--accent); cursor: pointer; }
  a { width: fit-content; gap: 6px; }
  .setup { margin-top: 14px; }
  p { font-size: 13px; line-height: 1.55; margin: 10px 0; }
  p:last-child { margin-bottom: 0; }
  strong { color: var(--text); font-size: 14px; }
  .warn { color: var(--warn); }
  .error { color: var(--danger); }
  .scroll { overflow: auto; max-height: 16rem; margin-top: 10px; }
  table { width: 100%; border-collapse: collapse; font-size: 13px; }
  td, th { text-align: left; padding: 10px; border-bottom: 1px solid var(--line); }
  th, small { color: var(--muted); }
  form { padding: 16px; border: 1px solid var(--warn); border-radius: 8px; margin-top: 14px; }
  form p { margin-top: 0; }
  label { display: grid; gap: 8px; margin-bottom: 10px; }
  input { max-width: 100%; min-width: 0; }
  button { margin: 4px 6px 4px 0; }
  @media(max-width: 600px) { .firmware { padding: 17px; } }
</style>
