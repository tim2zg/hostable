<script lang="ts">
 import {onMount,onDestroy} from 'svelte';
 import {apiGet,apiPost} from './api';
 import type {Job} from './jobs';
 let jobs:Job[]=[],selected:Job|null=null,error='',offset=0,filter='',busy=false,inspection:any=null,fetching=false;
 let timer:ReturnType<typeof setInterval>;
 const pageSize=50;
 async function choose(id:string){selected=await apiGet('/jobs/'+encodeURIComponent(id));inspection=null;window.location.hash='jobs/'+encodeURIComponent(id);}
 async function route(){const id=window.location.hash.slice(1).split('/')[1];if(id){try{selected=await apiGet('/jobs/'+encodeURIComponent(decodeURIComponent(id)));}catch(e:any){error=e.message;}}else{selected=null;inspection=null;}}
 async function refresh(){
  if(fetching)return;fetching=true;
  try{
   jobs=await apiGet('/jobs?limit='+pageSize+'&offset='+offset+(filter?'&status='+filter:''));
   if(selected)selected=await apiGet('/jobs/'+encodeURIComponent(selected.id));
   error='';
  }catch(e:any){error=e.message;}finally{fetching=false;}
 }
 async function act(action:string){
  if(!selected)return;busy=true;error='';
  try{if(action==='inspect')inspection=await apiPost('/jobs/'+selected.id+'/inspect',{});else if(action==='cancel')await apiPost('/jobs/'+selected.id+'/cancel',{});else await apiPost('/jobs/'+selected.id+'/recover',{action});await refresh();}catch(e:any){error=e.message;}finally{busy=false;}
 }
 function page(delta:number){offset=Math.max(0,offset+delta*pageSize);void refresh();}
 onMount(()=>{void route();void refresh();timer=setInterval(refresh,4000);window.addEventListener('hashchange',route);});
 onDestroy(()=>{clearInterval(timer);window.removeEventListener('hashchange',route);});
</script>
<div class="platform"><h1>Operation history</h1><p class="intro">Inspect partial resources, recover interrupted operations, and follow progress through a stable operation link.</p>
 <div class="fields"><label>Status<select bind:value={filter} on:change={()=>{offset=0;void refresh();}}><option value="">All statuses</option>{#each ['queued','running','succeeded','failed','interrupted','cancelled'] as s}<option>{s}</option>{/each}</select></label></div>
 <button disabled={fetching} on:click={refresh}>Refresh</button>{#if error}<p class="error" role="alert">{error}</p>{/if}
 <div class="panel scroll"><table><thead><tr><th>Operation</th><th>Resource</th><th>Status</th><th>Created</th><th></th></tr></thead><tbody>{#each jobs as job}<tr><td>{job.kind}</td><td>{job.resource}</td><td>{job.status}</td><td>{new Date(job.created_at*1000).toLocaleString()}</td><td><button class="secondary" on:click={()=>void choose(job.id).catch(e=>error=e.message)}>Details</button></td></tr>{/each}</tbody></table>{#if !jobs.length}<p class="muted">No operations on this page.</p>{/if}</div>
 <button class="secondary" disabled={offset===0||fetching} on:click={()=>page(-1)}>Previous</button><span class="muted">Page {Math.floor(offset/pageSize)+1}</span><button class="secondary" disabled={jobs.length<pageSize||fetching} on:click={()=>page(1)}>Next</button>
 <p class="muted">Completed history follows the manager's retention policy. Failed, cancelled and interrupted operations are retained for inspection.</p>
 {#if selected}<div class="panel"><h2>{selected.resource}: {selected.status}</h2><a href={'#jobs/'+encodeURIComponent(selected.id)}>{selected.id}</a><pre>{selected.events.map(e=>'['+e.step+'] '+e.message).join('\n')}</pre><button class="secondary" disabled={busy} on:click={()=>act('inspect')}>Inspect live resources</button>{#if selected.cancellable&&['queued','running'].includes(selected.status)}<button class="danger" disabled={busy||selected.cancel_requested} on:click={()=>act('cancel')}>{selected.cancel_requested?'Cancellation requested':'Request cancellation'}</button>{/if}{#if inspection?.job.id===selected.id}<pre>{JSON.stringify(inspection,null,2)}</pre>{#each inspection.actions as action}<button disabled={busy} on:click={()=>act(action)}>{action==='rollback'?'Recover previous container':action==='resume'?'Resume deployment':'Confirm completed update'}</button>{/each}{/if}</div>{/if}
</div>
