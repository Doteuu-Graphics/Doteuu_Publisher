<script lang="ts">
  import { onMount } from 'svelte';
  import { call } from './lib/api';
  import { app } from './lib/state.svelte';
  import NewProject from './components/NewProject.svelte';
  import ProjectView from './components/ProjectView.svelte';

  let version = $state('');

  onMount(async () => {
    await app.run(async () => {
      const info = await call<{ version: string }>('app.info');
      version = info.version;
      await app.loadList();
      if (app.projects.length > 0) await app.open(app.projects[0].id);
      else app.creating = true;
    });
  });
</script>

<div class="shell">
  <aside>
    <div class="brand">
      <span class="dot">dot.</span> 퍼블리셔
    </div>
    <div class="section">서버</div>
    {#each app.projects as p (p.id)}
      <button class="nav" class:active={!app.creating && app.current?.id === p.id} onclick={() => app.run(() => app.open(p.id))}>
        <span class="name">{p.name}</span>
        <span class="meta">{p.minecraft} · 서버 {p.servers} · 항목 {p.items}</span>
      </button>
    {/each}
    <button class="nav add" class:active={app.creating} onclick={() => (app.creating = true)}>+ 새 서버 만들기</button>
    <div class="foot muted small">v{version}</div>
  </aside>
  <main>
    {#if app.error}
      <div class="note danger top-error">{app.error}</div>
    {/if}
    {#if app.creating}
      <NewProject />
    {:else if app.current}
      <ProjectView />
    {/if}
  </main>
</div>

<style>
  .shell {
    display: flex;
    height: 100%;
  }
  aside {
    width: 248px;
    flex: none;
    background: var(--chrome);
    padding: 18px 12px;
    display: flex;
    flex-direction: column;
    gap: 3px;
    overflow-y: auto;
  }
  .brand {
    font-weight: 700;
    font-size: 17px;
    padding: 2px 10px 14px;
  }
  .dot {
    color: var(--accent);
  }
  .section {
    font-size: 12px;
    font-weight: 600;
    color: var(--muted);
    padding: 6px 10px;
  }
  .nav {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    text-align: left;
    background: transparent;
    padding: 8px 10px;
  }
  .nav:hover {
    background: var(--chrome-hover);
  }
  .nav.active {
    background: var(--surface);
  }
  .name {
    font-weight: 600;
  }
  .meta {
    font-size: 12px;
    color: var(--muted);
  }
  .add {
    color: var(--accent-ink);
    font-weight: 600;
    margin-top: 6px;
  }
  .foot {
    margin-top: auto;
    padding: 10px;
  }
  main {
    flex: 1;
    min-width: 0;
    overflow-y: auto;
    padding: 26px 32px 40px;
  }
  .top-error {
    margin-bottom: 14px;
  }
</style>
