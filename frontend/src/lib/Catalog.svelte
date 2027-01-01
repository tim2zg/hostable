<script lang="ts">
  import {onMount} from 'svelte';
  import {apiGet,apiPost} from './api';
  import Converter from './Converter.svelte';
  import Icon from './Icon.svelte';
  import SecureWebApp from './SecureWebApp.svelte';

  type Recipe = {
    id:string;version:number;title:string;description:string;image:string;
    health:{port?:number};validation:string;update:{mode:string};
    volumes:{container:string;size_gb:number}[];required_env:string[];
  };
  const example=JSON.stringify({
    schema_version:1,id:'my-app',version:1,title:'My app',description:'Application',image:'myorg/app:1',
    health:{port:8080,http_path:'/health'},update:{mode:'image'}
  },null,2);

  let omada=window.location.hash==='#catalog/omada';
  let recipes:Recipe[]=[];
  let selected:Recipe|null=null;
  let loading=false,loaded=false,importing=false,saving=false;
  let error='',source='',search='',message='';
  $: term=search.trim().toLowerCase();
  $: matching=recipes.filter(r=>[r.id,r.title,r.image,r.description].some(value=>value.toLowerCase().includes(term)));
  $: showOmada='omada controller alpine linux proxmox template mongodb'.includes(term);
  $: showCustom='custom image docker oci registry'.includes(term);
  $: showSecureWeb='secureweb secure web native alpine gateway relay database tunnel'.includes(term);

  async function refresh(){
    if(loading)return;
    loading=true;error='';
    try{
      const rows=await apiGet('/recipes');
      if(!Array.isArray(rows))throw new Error('Could not read the recipe catalog.');
      recipes=rows;
      loaded=true;
    }catch(e:any){error=e.message;}
    finally{loading=false;}
  }
  async function add(){
    if(saving)return;
    saving=true;error='';message='';
    try{
      const recipe=await apiPost('/recipes',JSON.parse(source));
      source='';importing=false;search='';
      message='Imported '+recipe.title+' v'+recipe.version+'.';
      await refresh();
    }catch(e:any){error=e.message;}
    finally{saving=false;}
  }
  function back(){
    omada=false;selected=null;
    if(window.location.hash==='#catalog/omada')window.location.hash='catalog';
    if(!loaded)void refresh();
  }
  function route(){
    if(window.location.hash==='#catalog/omada'){selected=null;omada=true;}
    else if(window.location.hash==='#catalog')back();
  }
  onMount(()=>{
    if(!omada)void refresh();
    window.addEventListener('hashchange',route);
    return ()=>window.removeEventListener('hashchange',route);
  });
</script>

{#if omada||selected}
  <button class="back" on:click={back}><Icon name="back" size={15}/> Back to recipes</button>
  {#if omada}
    <Converter omada />
  {:else if selected}
    <Converter recipe={{...selected,hostname:selected.id.replaceAll('_','-'),port:selected.health?.port||0}}/>
  {/if}
{:else}
  <header class="page-head">
    <div>
      <h1>Container recipes</h1>
      <p>Start with an image or template, then review sizing, storage and networking.</p>
    </div>
    <button class="secondary" aria-expanded={importing} on:click={()=>{importing=!importing;message='';}}>
      <Icon name={importing?'close':'plus'} size={15}/>{importing?'Cancel import':'Import recipe JSON'}
    </button>
  </header>
  {#if importing}
    <form class="panel" on:submit|preventDefault={add}>
      <label>Recipe definition<textarea rows="11" bind:value={source} required spellcheck="false" placeholder={example}></textarea></label>
      <div class="bar">
        <p class="muted">Import only trusted recipes. Custom updates can run shell commands. Saved versions are immutable.</p>
        <button class="primary" disabled={saving||loading}>{saving?'Importing…':'Import recipe'}</button>
      </div>
    </form>
  {/if}
  {#if error}
    <p class="error" role="alert">{error}
      {#if !importing}<button on:click={refresh}>Retry</button>{/if}
    </p>
  {/if}
  {#if message}<p class="success" role="status">{message}</p>{/if}
  {#if recipes.length>3||term}
    <label class="search">
      <Icon name="search" size={16}/>
      <input type="search" placeholder="Find a recipe or image" aria-label="Search recipes" bind:value={search}/>
    </label>
  {/if}
  <div class="cards">
    {#if showSecureWeb}<SecureWebApp />{/if}
    {#if showCustom}
      <article class="panel">
        <div class="kind"><Icon name="convert" size={19}/><span class="eyebrow">Docker · OCI</span></div>
        <h2>Custom image</h2>
        <p>Convert an image to an unprivileged LXC. Choose the application port, mounts and environment.</p>
        <div class="facts">
          <span>Linux amd64 · gzip layers</span>
          <span>Preview the resolved image digest before deployment.</span>
        </div>
        <a class="primary" href="#converter">Docker to LXC <Icon name="arrow" size={15}/></a>
      </article>
    {/if}
    {#if showOmada}
      <article class="panel">
        <div class="kind"><Icon name="network" size={19}/><span class="eyebrow">Alpine · CT template</span></div>
        <h2>Omada Controller</h2>
        <p>Run the controller and MongoDB together. Keep settings and device history on a dedicated volume.</p>
        <div class="facts">
          <span>6 GiB root · 12 GiB data by default</span>
          <span>Adjust both disks and choose a pool for each.</span>
        </div>
        <button class="secondary" on:click={()=>omada=true}>Configure Omada <Icon name="arrow" size={15}/></button>
      </article>
    {/if}
    {#each matching as recipe (recipe.id+'@'+recipe.version)}
      <article class="panel">
        <div class="kind"><Icon name="box" size={19}/><span class="eyebrow">Recipe · v{recipe.version}</span></div>
        <h2>{recipe.title}</h2>
        <p>{recipe.description}</p>
        <div class="facts">
          <code>{recipe.image}</code>
          <span>{recipe.update.mode} updates{recipe.health?.port?' · port '+recipe.health.port:''}</span>
          {#if recipe.validation}<span>{recipe.validation}</span>{/if}
          {#if recipe.required_env?.length}<span>Requires <code>{recipe.required_env.join(', ')}</code></span>{/if}
        </div>
        <button class="secondary" on:click={()=>selected=recipe}>Configure deployment <Icon name="arrow" size={15}/></button>
      </article>
    {/each}
  </div>
  {#if loading}
    <p class="muted" role="status">Loading recipes…</p>
  {:else if !showOmada&&!showCustom&&!showSecureWeb&&!matching.length}
    <p class="empty">No recipes match that search. <button on:click={()=>search=''}>Clear search</button></p>
  {/if}
{/if}

<style>
  .back { min-height:0; padding:0; margin-bottom:15px; background:none; border:none; color:var(--muted); }
  .back:hover:enabled { color:var(--accent); background:none; }
  .cards { display:grid; gap:15px; grid-template-columns:repeat(auto-fill,minmax(min(265px,100%),1fr)); }
  article { display:flex; flex-direction:column; align-items:flex-start; overflow-wrap:anywhere; }
  article h2 { margin-top:18px; font-size:18px; }
  article p { font-size:13px; line-height:1.6; margin:7px 0 18px; }
  .kind,.bar,.search { display:flex; align-items:center; gap:9px; }
  .kind,.success { color:var(--accent); }
  .facts { display:grid; gap:4px; margin-top:auto; padding:14px 0 18px; border-top:1px solid var(--line); width:100%; color:var(--muted); font-size:12px; }
  .facts span:first-letter { text-transform:uppercase; }
  code { color:var(--text); font-size:12px; }
  .bar { justify-content:space-between; flex-wrap:wrap; margin-top:12px; font-size:13px; }
  form,.error,.success,.search { margin-bottom:16px; }
  form button { flex:none; }
  textarea { display:block; width:100%; margin-top:9px; font-family:var(--mono); font-size:13px; }
  .search { width:min(360px,100%); position:relative; color:var(--muted); }
  .search :global(svg) { position:absolute; left:12px; pointer-events:none; }
  .search input { padding-left:36px; width:100%; color:var(--text); }
  .empty,p[role=status] { margin-top:16px; }
</style>
