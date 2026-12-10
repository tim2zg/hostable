<script lang="ts">
 import {onMount,onDestroy} from 'svelte';
 import {apiGet,apiPost,apiPut} from './api';
 import {watchJob,type TaskEvent} from './jobs';
 let health:any[]=[],recovery:any=null,instances:any[]=[],error='',busy=false,target='',interval=0,backupId='',task='',status='',events:TaskEvent[]=[];
 let maxBackupAge=24,maxDrillAge=168,targetRestore=3600,stopWatch:(()=>void)|undefined;
 const date=(seconds:number|null)=>seconds?new Date(seconds*1000).toLocaleString():'None recorded';
 const duration=(seconds:number|null)=>seconds==null?'Not measured':seconds<60?seconds+' seconds':Math.round(seconds/60)+' minutes';
 async function action(fn:()=>Promise<void>){busy=true;error='';try{await fn();}catch(e:any){error=e.message;}finally{busy=false;}}
 async function load(){
  [health,recovery,instances]=await Promise.all([apiGet('/monitoring'),apiGet('/recovery'),apiGet('/databases')]);
  const p=recovery.policy;target=p.target_instance_id||'';interval=p.interval_hours;maxBackupAge=p.max_backup_age_hours;maxDrillAge=p.max_drill_age_hours;targetRestore=p.target_restore_seconds;
 }
 async function refresh(){await action(load);}
 async function collect(){await action(async()=>{health=await apiPost('/monitoring/refresh',{});recovery=await apiGet('/recovery');});}
 async function save(){await action(async()=>{await apiPut('/recovery/policy',{target_instance_id:target||null,interval_hours:interval,max_backup_age_hours:maxBackupAge,max_drill_age_hours:maxDrillAge,target_restore_seconds:targetRestore});await load();});}
 async function verify(){await action(async()=>{const r=await apiPost('/databases/backups/'+encodeURIComponent(backupId)+'/verify',{target_instance_id:target});task=r.task_id;stopWatch?.();stopWatch=watchJob(task,(ev,s)=>{events=ev;status=s;if(['succeeded','failed','interrupted'].includes(s))void refresh();});});}
 onMount(()=>void refresh());onDestroy(()=>stopWatch?.());
</script>
<div class="platform"><h1>Health and recovery</h1><p class="intro">Measure backup freshness and verified restore time against your recovery targets.</p>
 <button disabled={busy} on:click={refresh}>Refresh reports</button><button class="secondary" disabled={busy} on:click={collect}>Check live health</button>{#if error}<p class="error" role="alert">{error}</p>{/if}
 {#if recovery}
  <div class="panel"><h2>Recovery targets</h2><form on:submit|preventDefault={save}><div class="fields">
   <label>Maximum backup age (hours)<input type="number" min="0" max="8760" required bind:value={maxBackupAge}/></label>
   <label>Maximum age of successful restore drill (hours)<input type="number" min="0" max="8760" required bind:value={maxDrillAge}/></label>
   <label>Target verified restore duration (seconds)<input type="number" min="0" max="86400" required bind:value={targetRestore}/></label>
   <label>Verification instance<select bind:value={target}><option value="">Choose a separate instance</option>{#each instances.filter(i=>i.status==='ready') as i}<option value={i.id}>{i.name}</option>{/each}</select></label>
   <label>Restore drill interval (hours)<input type="number" min="0" max="8760" required bind:value={interval}/></label>
  </div><p class="muted">Zero disables a target or scheduled drills. Targets detect gaps; configure database backup schedules separately. Drill time measures restore, verification and cleanup, excluding manual incident response and client cutover.</p><button disabled={busy}>Save targets and drill schedule</button></form>
  <div class="scroll"><table><thead><tr><th>Application</th><th>Backup age</th><th>Last verified restore</th><th>Measured restore</th><th>Status</th></tr></thead><tbody>{#each recovery.objectives||[] as r}<tr><td>{r.name}</td><td>{duration(r.backup_age_seconds)}</td><td>{date(r.last_verified_at)}</td><td>{duration(r.restore_duration_seconds)}</td><td>{r.status}{#each r.alerts as warning}<p class="error">{warning}</p>{/each}</td></tr>{/each}</tbody></table></div></div>
  <div class="panel"><h2>Alert delivery</h2><p>{recovery.notifications.configured?'HTTPS webhook configured':'Webhook not configured'}</p><p>{recovery.notifications.active_alerts} active warnings · {recovery.notifications.pending_transitions} pending notifications</p><p class="muted">Last successful delivery: {date(recovery.notifications.last_success_at)}</p>{#if recovery.notifications.error}<p class="error">{recovery.notifications.error}</p><p>Next retry: {date(recovery.notifications.next_attempt_at)}</p>{/if}<p class="muted">The manager sends new warnings and recovery notices, retries failed delivery, and includes event IDs for deduplication. Configure the webhook URL and optional bearer token in the manager environment.</p></div>
  <div class="panel"><h2>Backups and verification</h2><p>Encryption: {recovery.encrypted_backups?'GPG recipient configured':'Not configured'}</p><p>Backup destination: <code>{recovery.backup_directory}</code></p>{#if !recovery.independent_destination_configured}<p class="error">Configure a separate mounted backup destination to survive loss of the manager disk.</p>{/if}<p class="muted">A configured destination does not prove independent storage. Test recovery after loss of the manager.</p>
   <form on:submit|preventDefault={verify}><label>Backup ID<input required bind:value={backupId} placeholder="backup_..."/></label><button disabled={busy||!target}>Verify this backup now</button></form>
   <h3>Restore drill results</h3>{#each recovery.verification as v}<p><code>{v.backup_id}</code> · {v.status} · {date(v.finished_at)} · {duration(v.duration_seconds)}</p>{#if v.error}<p class="error">{v.error}</p>{/if}{/each}<details><summary>Retained verification targets</summary><pre>{JSON.stringify(recovery.retained_targets,null,2)}</pre></details><p class="muted">{recovery.pitr}</p>
  </div>
 {/if}
 <div class="cards">{#each health.filter(r=>r.kind!=='recovery') as r}<div class="panel"><h2>{r.name}</h2><p>{r.kind} · {r.status} · {r.application_health||''}</p><p class="muted">Observed {date(r.observed_at)}</p>{#if r.connections}<p>Connections: {r.connections.used}/{r.connections.max}</p>{/if}{#each r.backups||[] as b}<p>{b.name}: last backup {date(b.last_backup_at)}</p>{/each}{#each r.alerts||[] as a}<p class="error">{a}</p>{/each}{#if r.filesystem_usage}<details><summary>Mounted filesystem capacity</summary><pre>{r.filesystem_usage}</pre></details>{/if}{#if r.metrics}<details><summary>Resource metrics</summary><pre>{JSON.stringify(r.metrics,null,2)}</pre></details>{/if}</div>{/each}</div>
 {#if task}<div class="panel"><h2>Verification: {status}</h2><a href={'#jobs/'+encodeURIComponent(task)}>Open operation details</a><pre>{events.map(e=>'['+e.step+'] '+e.message).join('\n')}</pre></div>{/if}
</div>
