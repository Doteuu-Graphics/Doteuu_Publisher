<script lang="ts">
  import { app } from '../lib/state.svelte';
  import ContentTab from './ContentTab.svelte';
  import ServersTab from './ServersTab.svelte';
  import FilesTab from './FilesTab.svelte';
  import PublishTab from './PublishTab.svelte';
  import SettingsTab from './SettingsTab.svelte';

  type Tab = 'content' | 'servers' | 'files' | 'publish' | 'settings';
  let tab = $state<Tab>('content');
  const tabs: { id: Tab; label: string }[] = [
    { id: 'content', label: '모드·플러그인' },
    { id: 'files', label: '직접 만든 파일' },
    { id: 'servers', label: '서버 구성' },
    { id: 'publish', label: '게시' },
    { id: 'settings', label: '설정' },
  ];
  const p = $derived(app.current!);
</script>

<header>
  <div>
    <h1>{p.name}</h1>
    <div class="muted small">
      {p.minecraft} · {p.loader ? `${p.loader.type} ${p.loader.version}` : '바닐라'} · {p.address.host}{p.address.port ? `:${p.address.port}` : ''}
      {#if p.bedrock}· 베드락 {p.bedrock.host}:{p.bedrock.port ?? 19132}{/if}
    </div>
  </div>
  <nav class="row">
    {#each tabs as t}
      <button class:active={tab === t.id} onclick={() => (tab = t.id)}>{t.label}</button>
    {/each}
  </nav>
</header>

{#key p.id}
  {#if tab === 'content'}<ContentTab />
  {:else if tab === 'files'}<FilesTab />
  {:else if tab === 'servers'}<ServersTab />
  {:else if tab === 'publish'}<PublishTab />
  {:else}<SettingsTab />{/if}
{/key}

<style>
  header {
    display: flex;
    flex-direction: column;
    gap: 14px;
    margin-bottom: 20px;
  }
  nav button {
    background: transparent;
    color: var(--muted);
    font-weight: 600;
  }
  nav button.active {
    background: var(--surface);
    color: var(--text);
  }
</style>
