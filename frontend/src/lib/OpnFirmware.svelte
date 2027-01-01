<script lang="ts">
  import {onMount} from 'svelte';
  import {apiGet,apiPost} from './api';

  type Package={name:string,old:string,new:string,reason:string};
  type Result={configured:boolean,origin:string,allow_updates:boolean,phase:string,checked_at:number,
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
  let panel:HTMLElement;
  $: details=state?.details;
  $: tracking=['starting','running','reboot'].includes(state?.phase||'') || submitted;
  function clearReview(){review='';typed='';}
  async function request(action=''){
    if(busy)return;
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
    const jump=()=>{if(location.hash==='#settings/opnsense')panel.scrollIntoView({block:'start'});};
    jump();
    void request().then(jump);
    window.addEventListener('hashchange',jump);
    const timer=setInterval(()=>{if(tracking && !document.hidden)void request();},5000);
    return ()=>{clearInterval(timer);window.removeEventListener('hashchange',jump);};
  });
</script>

<div class="panel firmware" bind:this={panel}>
  <div class="heading"><h2>OPNsense firmware</h2><a href="#opnsense">Dashboard →</a></div>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if state?.configured===false}
    <p class="muted">Connect a firewall from the OPNsense dashboard to check for firmware updates.</p>
  {:else if state}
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
      <p class="muted">Installation is disabled. Enable it on the manager to allow manually confirmed updates.</p>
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
      <button disabled={busy||tracking} on:click={()=>request('check')}>Check OPNsense for updates</button>
      {#if state.review && !error && !tracking}
        <button class="secondary" disabled={busy} on:click={()=>review=state?.review||''}>Review installation</button>
      {/if}
    {/if}
    <p class="muted">Hostable automatic updates never install firewall firmware.</p>
  {/if}
  {#if busy}<p role="status">Contacting OPNsense…</p>{/if}
  {#if error&&!busy}<button class="secondary" on:click={()=>request()}>Refresh firmware status</button>{/if}
</div>

<style>
  .firmware{overflow-wrap:anywhere;scroll-margin-top:1.5rem}
  .heading{display:flex;justify-content:space-between;align-items:center;gap:1rem;flex-wrap:wrap;margin-bottom:.8rem}
  h2{margin:0}.warn{color:#fbbf24}
  a,summary{color:#7dd3fc;text-underline-offset:.2em;cursor:pointer}
  .scroll{max-height:16rem}
  form{padding:1rem;border:1px solid #92400e;border-radius:.6rem}
  form p{margin-top:0}label{margin-bottom:.7rem}
</style>
