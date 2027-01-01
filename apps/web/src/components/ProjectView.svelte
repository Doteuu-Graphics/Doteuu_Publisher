<script lang="ts">
  import { app } from '../lib/state.svelte';
  import WorkBar from './WorkBar.svelte';
  import ContentTab from './ContentTab.svelte';
  import PreloadTab from './PreloadTab.svelte';
  import L10nTab from './L10nTab.svelte';
  import ServersTab from './ServersTab.svelte';
  import FilesTab from './FilesTab.svelte';
  import ConfigsTab from './ConfigsTab.svelte';
  import SettingsTab from './SettingsTab.svelte';
  import NoticesTab from './NoticesTab.svelte';

  const p = $derived(app.current!);
</script>

{#if app.dist?.work}{#key app.dist.id}<WorkBar quiet />{/key}{/if}
<header>
  {#if app.dist}
    <button class="crumb" onclick={() => app.run(() => app.openDist(app.dist!.id))}>{app.dist.name} ›</button>
  {/if}
  <h1>{p.name}</h1>
  <div class="muted meta" title={p.bedrock ? `베드락 ${p.bedrock.host}:${p.bedrock.port ?? 19132}` : ''}>
    {p.minecraft} · {p.loader ? p.loader.type : '바닐라'} · {p.address.host}{p.address.port ? `:${p.address.port}` : ''}
  </div>
</header>

{#key p.id}
  {#if app.tab === 'content'}<ContentTab />
  {:else if app.tab === 'preload'}<PreloadTab />
  {:else if app.tab === 'l10n'}<L10nTab />
  {:else if app.tab === 'files'}<FilesTab />
  {:else if app.tab === 'configs'}<ConfigsTab />
  {:else if app.tab === 'servers'}<ServersTab />
  {:else if app.tab === 'notices'}<NoticesTab />
  {:else}<SettingsTab />{/if}
{/key}

<style>
  header {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin: 4px 0 20px;
  }
  .meta {
    font-size: 13px;
  }
  .crumb {
    align-self: flex-start;
    background: transparent;
    padding: 0;
    font-size: 13px;
    color: var(--muted);
  }
  .crumb:hover:not(:disabled) {
    background: transparent;
    color: var(--accent-ink);
  }
</style>
