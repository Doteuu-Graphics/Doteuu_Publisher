<script lang="ts">
  import { onMount } from 'svelte';
  import { call } from './lib/api';
  import { app, TABS } from './lib/state.svelte';
  import { applyTheme, loadTheme } from './lib/theme';
  import { inTauri, win } from './lib/window';
  import NewProject from './components/NewProject.svelte';
  import ProjectView from './components/ProjectView.svelte';
  import AppSettings from './components/AppSettings.svelte';
  import AccountPage from './components/AccountPage.svelte';

  let version = $state('');
  let maximized = $state(false);

  onMount(() => {
    applyTheme(loadTheme());
    app.run(async () => {
      const info = await call<{ version: string; dataDir: string }>('app.info');
      version = info.version;
      app.dataDir = info.dataDir;
      await app.loadList();
      if (app.projects.length > 0) await app.open(app.projects[0].id);
      else app.view = 'new';
    });
    if (inTauri) {
      const sync = async () => (maximized = await win.isMaximized());
      sync();
      const off = win.onResized(sync);
      return () => {
        off.then((f) => f());
      };
    }
  });

  const showTabs = $derived(app.view === 'project' && !!app.current);
</script>

<div class="frame">
  <header class="topbar" data-tauri-drag-region>
    <div class="brand" data-tauri-drag-region>
      <span class="logo" data-tauri-drag-region>dot<span class="logo-dot"></span></span>
      <span class="product" data-tauri-drag-region>Publisher</span>
    </div>

    <nav class="tabs" data-tauri-drag-region>
      {#if showTabs}
        {#each TABS as t}
          <button class="tab" class:active={app.tab === t.id} onclick={() => (app.tab = t.id)}>{t.label}</button>
        {/each}
      {/if}
    </nav>

    <div class="right" data-tauri-drag-region>
      <button class="icon" class:active={app.view === 'settings'} title="설정" aria-label="설정" onclick={() => (app.view = app.view === 'settings' ? 'project' : 'settings')}>
        <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
          <circle cx="12" cy="12" r="3" />
          <path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z" />
        </svg>
      </button>
      <button class="account" class:active={app.view === 'account'} onclick={() => (app.view = app.view === 'account' ? 'project' : 'account')}>
        <span class="avatar">
          <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="12" cy="8" r="4" /><path d="M4 21c1.5-4 4.5-6 8-6s6.5 2 8 6" /></svg>
        </span>
        <span>계정</span>
      </button>
      {#if inTauri}
        <span class="gap"></span>
        <button class="win" title="최소화" aria-label="최소화" onclick={win.minimize}>
          <svg viewBox="0 0 12 12" width="12" height="12"><path d="M2 6h8" stroke="currentColor" stroke-width="1.2" /></svg>
        </button>
        <button class="win" title={maximized ? '이전 크기로' : '최대화'} aria-label="최대화" onclick={win.toggleMaximize}>
          {#if maximized}
            <svg viewBox="0 0 12 12" width="12" height="12" fill="none" stroke="currentColor" stroke-width="1.1"><rect x="2" y="3.5" width="6.5" height="6.5" rx="1" /><path d="M4 3.5V2.5a.5.5 0 0 1 .5-.5H9.5a.5.5 0 0 1 .5.5V7.5a.5.5 0 0 1-.5.5H8.5" /></svg>
          {:else}
            <svg viewBox="0 0 12 12" width="12" height="12" fill="none" stroke="currentColor" stroke-width="1.1"><rect x="2" y="2" width="8" height="8" rx="1.2" /></svg>
          {/if}
        </button>
        <button class="win close" title="닫기" aria-label="닫기" onclick={win.close}>
          <svg viewBox="0 0 12 12" width="12" height="12"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7" stroke="currentColor" stroke-width="1.2" /></svg>
        </button>
      {/if}
    </div>
  </header>

  <div class="body">
    <aside class="glass sidebar">
      <div class="section">서버</div>
      {#each app.projects as p (p.id)}
        <button class="nav" class:active={app.view === 'project' && app.current?.id === p.id} onclick={() => app.run(() => app.open(p.id))}>
          <span class="badge">{p.name.slice(0, 1)}</span>
          <span class="nav-text">
            <span class="name">{p.name}</span>
            <span class="meta">{p.minecraft} · 서버 {p.servers} · 항목 {p.items}</span>
          </span>
        </button>
      {/each}
      <button class="nav add" class:active={app.view === 'new'} onclick={() => (app.view = 'new')}>
        <span class="badge plus">+</span>
        <span class="name">새 서버 만들기</span>
      </button>
      <div class="foot muted small">Dot Publisher {version}</div>
    </aside>

    <main>
      {#if app.error}
        <div class="note danger top-error">{app.error}</div>
      {/if}
      {#if app.view === 'new'}
        <NewProject />
      {:else if app.view === 'settings'}
        <AppSettings {version} />
      {:else if app.view === 'account'}
        <AccountPage />
      {:else if app.current}
        <ProjectView />
      {/if}
    </main>
  </div>
</div>

<style>
  .frame {
    display: flex;
    flex-direction: column;
    height: 100%;
  }
  .topbar {
    height: 56px;
    flex: none;
    display: grid;
    grid-template-columns: 1fr auto 1fr;
    align-items: center;
    padding: 0 8px 0 22px;
    user-select: none;
  }
  .brand {
    display: flex;
    align-items: flex-end;
    gap: 10px;
    height: 100%;
    padding-bottom: 14px;
  }
  .logo {
    font-size: 24px;
    font-weight: 800;
    letter-spacing: -0.04em;
    line-height: 1;
    display: inline-flex;
    align-items: flex-end;
  }
  .logo-dot {
    width: 7px;
    height: 7px;
    border-radius: 4px;
    background: var(--accent);
    margin: 0 0 3px 2px;
  }
  .product {
    font-size: 13px;
    color: var(--muted);
    margin-bottom: 1px;
  }
  .tabs {
    display: flex;
    gap: 4px;
    height: 100%;
    align-items: center;
  }
  .tab {
    background: transparent;
    color: var(--muted);
    padding: 7px 16px;
    border-radius: 10px;
  }
  .tab:hover:not(:disabled) {
    background: var(--glass);
  }
  .tab.active {
    background: var(--glass-strong);
    color: var(--text);
    font-weight: 600;
  }
  .right {
    display: flex;
    justify-content: flex-end;
    align-items: center;
    gap: 6px;
    height: 100%;
  }
  .icon {
    width: 36px;
    height: 36px;
    padding: 0;
    display: grid;
    place-items: center;
    background: var(--glass);
    border-radius: 999px;
    color: var(--muted);
  }
  .icon.active,
  .icon:hover {
    color: var(--text);
  }
  .account {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 5px 14px 5px 6px;
    border-radius: 999px;
    font-size: 13px;
  }
  .account.active {
    background: var(--glass-strong);
  }
  .avatar {
    width: 26px;
    height: 26px;
    border-radius: 13px;
    background: var(--accent-soft);
    color: var(--accent-ink);
    display: grid;
    place-items: center;
  }
  .gap {
    width: 8px;
  }
  .win {
    width: 40px;
    height: 34px;
    padding: 0;
    display: grid;
    place-items: center;
    background: transparent;
    color: var(--muted);
    border-radius: 8px;
  }
  .win:hover:not(:disabled) {
    background: var(--glass-strong);
    color: var(--text);
  }
  .win.close:hover:not(:disabled) {
    background: #c42b1c;
    color: #fff;
  }
  .body {
    flex: 1;
    min-height: 0;
    display: flex;
    gap: 14px;
    padding: 0 14px 14px;
  }
  .sidebar {
    width: 244px;
    flex: none;
    border-radius: var(--radius);
    padding: 14px 10px;
    display: flex;
    flex-direction: column;
    gap: 3px;
    overflow-y: auto;
  }
  .section {
    font-size: 12px;
    font-weight: 600;
    color: var(--muted);
    padding: 2px 10px 8px;
  }
  .nav {
    display: flex;
    align-items: center;
    gap: 10px;
    text-align: left;
    background: transparent;
    padding: 7px 8px;
  }
  .nav:hover:not(:disabled) {
    background: var(--glass);
  }
  .nav.active {
    background: var(--glass-strong);
  }
  .badge {
    width: 34px;
    height: 34px;
    flex: none;
    border-radius: 11px;
    display: grid;
    place-items: center;
    font-weight: 700;
    background: var(--accent-soft);
    color: var(--accent-ink);
  }
  .badge.plus {
    background: var(--glass);
    color: var(--muted);
    font-weight: 500;
    font-size: 18px;
  }
  .nav-text {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .name {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .meta {
    font-size: 12px;
    color: var(--muted);
  }
  .add .name {
    color: var(--muted);
    font-weight: 500;
  }
  .foot {
    margin-top: auto;
    padding: 10px;
  }
  main {
    flex: 1;
    min-width: 0;
    overflow-y: auto;
    padding: 6px 6px 30px;
  }
  .top-error {
    margin-bottom: 14px;
  }
</style>
