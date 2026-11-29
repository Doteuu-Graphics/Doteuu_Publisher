<script lang="ts">
  import { app } from '../lib/state.svelte';
  import ContentTab from './ContentTab.svelte';
  import L10nTab from './L10nTab.svelte';
  import ServersTab from './ServersTab.svelte';
  import FilesTab from './FilesTab.svelte';
  import PublishTab from './PublishTab.svelte';
  import SettingsTab from './SettingsTab.svelte';
  import LauncherLook from './LauncherLook.svelte';

  const p = $derived(app.current!);
</script>

<header>
  <h1>{p.name}</h1>
  <div class="muted small">
    {p.minecraft} · {p.loader ? `${p.loader.type} ${p.loader.version}` : '바닐라'} · {p.address.host}{p.address.port ? `:${p.address.port}` : ''}
    {#if p.bedrock}· 베드락 {p.bedrock.host}:{p.bedrock.port ?? 19132}{/if}
  </div>
</header>

{#key p.id}
  {#if app.tab === 'content'}<ContentTab />
  {:else if app.tab === 'l10n'}<L10nTab />
  {:else if app.tab === 'files'}<FilesTab />
  {:else if app.tab === 'servers'}<ServersTab />
  {:else if app.tab === 'publish'}<PublishTab />
  {:else}<LauncherLook /><SettingsTab />{/if}
{/key}

<style>
  header {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin: 4px 0 18px;
  }
</style>
