<script lang="ts">
  import {onMount} from 'svelte';
  import {apiGet,apiPost} from './api';
  import {watchJob,type TaskEvent} from './jobs';

  export let id:string;
  export let operation:string|null=null;
  export let refreshParent:()=>void=()=>{};
  type Info={current:string,target:string|null,newest:string,pools:string[],preferred:string|null};
  let info:Info|undefined, pool='',error='',busy=false;
  let task='',phase='',events:TaskEvent[]=[];
  let stop:(()=>void)|undefined;
  const path='/workloads/'+encodeURIComponent(id)+'/omada';
  async function probe(){
    if(busy)return;
    busy=true; error=''; info=undefined;
    try{
      const result:Info=await apiGet(path);
      pool=[pool,result.preferred].find(p=>p && result.pools.includes(p)) ||
        (result.pools.length===1?result.pools[0]:'');
      info=result;
    }catch(e:any){error=e.message;}
    finally{busy=false;}
  }
  function monitor(job:string){
    stop?.(); task=job;phase='queued';events=[];
    stop=watchJob(job,(log,status)=>{
      events=log;phase=status;
      if(['succeeded','failed','interrupted','cancelled'].includes(status)){
        task='';refreshParent();
        if(status!=='interrupted')void probe();
      }
    });
  }
  async function update(){
    if(busy||task||!info?.target||!pool)return;
    busy=true;error='';phase='';
    try{
      const result=await apiPost(path,{version:info.target,backup_storage:pool});
      monitor(result.task_id);
    }catch(e:any){error=e.message;}
    finally{busy=false;}
  }
  onMount(()=>{
    if(operation)monitor(operation);else void probe();
    return ()=>stop?.();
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
        <button disabled={!pool||busy} on:click={update}>Update Omada</button>
      {:else if info.current!==info.newest}
        <p>Installed {info.current}. Version {info.newest} is outside the supported update series.</p>
      {:else}
        <p class="ok">{info.current} · Up to date</p>
      {/if}
    {/if}
    {#if busy}<p role="status">Checking Omada…</p>
    {:else}<button class="secondary" on:click={probe}>Check again</button>{/if}
  {/if}
</div>
<style>
  .omada{border-top:1px solid #334155;margin:.9rem 0;padding-top:1rem;overflow-wrap:anywhere}
  strong{color:#e2e8f0}.ok{color:#5eead4}p{margin:.7rem 0}
  a{color:#7dd3fc}select{max-width:100%}
</style>
