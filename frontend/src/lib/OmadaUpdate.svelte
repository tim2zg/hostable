<script lang="ts">
  import {onMount} from 'svelte';
  import {apiGet,apiPost} from './api';
  import {watchJob,type TaskEvent} from './jobs';
  import {readOnly} from './access';
  import Icon from './Icon.svelte';

  export let id:string;
  export let operation:string|null=null;
  export let refreshParent:()=>void=()=>{};
  type Info={current:string,target:string|null,newest:string,pools:string[],preferred:string|null};
  let info:Info|undefined, pool='',error='',busy=false;
  let task='',phase='',events:TaskEvent[]=[];
  let stop:(()=>void)|undefined;
  const controller = new AbortController();
  const path='/workloads/'+encodeURIComponent(id)+'/omada';
  async function probe(){
    if(busy)return;
    busy=true; error=''; info=undefined;
    try{
      const result:Info=await apiGet(path, controller.signal);
      pool=[pool,result.preferred].find(p=>p && result.pools.includes(p)) ||
        (result.pools.length===1?result.pools[0]:'');
      info=result;
    }catch(e:any){error=e.message;}
    finally{busy=false;}
  }
  function monitor(job:string){
    if(controller.signal.aborted)return;
    stop?.(); task=job;phase='queued';events=[];
    stop=watchJob(job,(log,status)=>{
      events=log;phase=status;
      if(['succeeded','failed','interrupted','cancelled'].includes(status)){
        stop?.();task='';refreshParent();
        if(status!=='interrupted')void probe();
      }
    });
  }
  async function update(){
    if($readOnly||operation||busy||task||!info?.target||!pool)return;
    busy=true;error='';phase='';
    try{
      const result=await apiPost(path,{version:info.target,backup_storage:pool});
      monitor(result.task_id);
    }catch(e:any){error=e.message;}
    finally{busy=false;}
  }
  onMount(()=>{
    if(operation)monitor(operation);else void probe();
    return ()=>{controller.abort();stop?.();};
  });
</script>
<div class="omada">
  <strong>Omada Controller</strong>
  {#if task}
    <p role="status">{events.at(-1)?.message||'Starting Omada update…'}</p>
    <a href={'#jobs/'+encodeURIComponent(task)}>View update progress →</a>
  {:else}
    {#if phase==='succeeded'}<p class="ok" role="status">Update verified</p>
    {:else if phase && phase!=='queued'}<p class="error">Operation {phase}. Check <a href="#jobs">Operation history</a> before retrying.</p>{/if}
    {#if error}<p role="alert" class="error">{error}</p>{/if}
    {#if info && !error}
      {#if info.target}
        <p><b>{info.current}</b> → <b>{info.target}</b></p>
        {#if info.pools.length}
          <label>Backup destination
            <select bind:value={pool} disabled={busy}>
              <option value="" disabled>Choose storage</option>
              {#each info.pools as name}<option value={name}>{name}</option>{/each}
            </select>
          </label>
        {:else}
          <p class="error">Enable a Proxmox backup destination on this node before updating.</p>
        {/if}
        <p class="muted">Backs up this guest, takes a rollback snapshot and restarts the controller. Expect a brief interruption.</p>
        <button class="primary" disabled={$readOnly || !!operation || !pool || busy} on:click={update}>Update Omada</button>
      {:else if info.current!==info.newest}
        <p>Installed {info.current}. Version {info.newest} is outside the supported update series.</p>
      {:else}
        <p class="ok">{info.current} · Up to date</p>
      {/if}
    {/if}
    {#if busy}<p role="status">Checking Omada…</p>
    {:else}<button class="secondary" on:click={probe}><Icon name="refresh" size={14} /> Check again</button>{/if}
  {/if}
</div>
<style>
  .omada { border-top: 1px solid var(--line); margin-top: 15px; padding-top: 15px; overflow-wrap: anywhere; }
  strong { font-weight: 600; }
  .ok { color: var(--accent); }
  .error { color: var(--danger); }
  p { margin: 10px 0; font-size: 13px; line-height: 1.5; }
  label { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; font-size: 13px; }
  select { max-width: 100%; }
  button { margin: 4px 6px 0 0; }
</style>
