<script lang="ts">
  import { onMount } from 'svelte';
  import { call } from './lib/api';
  import { app, PROJECT_TABS, TABS } from './lib/state.svelte';
  import { applyTheme, loadTheme } from './lib/theme';
  import { inTauri, win } from './lib/window';
  import NewProject from './components/NewProject.svelte';
  import ProjectView from './components/ProjectView.svelte';
  import AppSettings from './components/AppSettings.svelte';
  import AccountPage from './components/AccountPage.svelte';
  import Wordmark from './components/Wordmark.svelte';
  import Dashboard from './components/Dashboard.svelte';
  import ProjectsPage from './components/ProjectsPage.svelte';
  import NewDist from './components/NewDist.svelte';
  import DistView from './components/DistView.svelte';
  import UpdateDialog from './components/UpdateDialog.svelte';
  import { updates } from './lib/update.svelte';

  let version = $state('');
  let maximized = $state(false);

  onMount(() => {
    applyTheme(loadTheme());
    app.run(async () => {
      const info = await call<{ version: string; dataDir: string }>('app.info');
      version = info.version;
      app.dataDir = info.dataDir;
      await app.loadList();
      app.view = 'dashboard';
    });
    updates.start();
    if (inTauri) {
      const sync = async () => (maximized = await win.isMaximized());
      sync();
      const off = win.onResized(sync);
      return () => {
        off.then((f) => f());
      };
    }
  });

  const tabs = $derived(
    app.view === 'server' && app.current
      ? TABS.map((t) => ({ ...t, active: app.tab === t.id, go: () => (app.tab = t.id) }))
      : app.view === 'project' && app.dist
        ? PROJECT_TABS.map((t) => ({ ...t, active: app.projectTab === t.id, go: () => (app.projectTab = t.id) }))
        : [],
  );
  const openServers = $derived(app.dists.find((d) => d.id === app.dist?.id)?.servers ?? []);
  const inProject = $derived(['project', 'server', 'new-server'].includes(app.view));
  // 판 표시: 새 판이 있으면 배지가 깜빡이고, 올려 두면 알려 준다. 누르면 업데이트 창
  const shownVersion = $derived(updates.info?.current ?? version);
  const newer = $derived(updates.info?.latest?.version ?? null);
  const versionTip = $derived(newer ? `새 버전이 나왔어요: v${newer} (눌러서 업데이트)` : '도트 퍼블리셔 버전 · 눌러서 업데이트 확인');
</script>

<div class="frame">
  <header class="topbar" data-tauri-drag-region>
    <div class="brand" data-tauri-drag-region>
      <Wordmark height={26} />
    </div>

    <nav class="tabs" data-tauri-drag-region>
      {#each tabs as t (t.id)}
        <button class="tab" class:active={t.active} onclick={t.go}>{t.label}</button>
      {/each}
    </nav>

    <div class="right" data-tauri-drag-region>
      {#if shownVersion}
        <button class="ver" class:has={newer} aria-label={versionTip} onclick={() => (updates.open = true)}>
          <span>v{shownVersion}</span>
          {#if newer}<span class="pulse" aria-hidden="true"></span>{/if}
          <span class="tip" role="tooltip">{versionTip}</span>
        </button>
      {/if}
      <button class="icon" class:active={app.view === 'settings'} title="설정" aria-label="설정" onclick={() => (app.view = app.view === 'settings' ? 'dashboard' : 'settings')}>
        <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
          <circle cx="12" cy="12" r="3" />
          <path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z" />
        </svg>
      </button>
      <button class="account" aria-label="계정" class:active={app.view === 'account'} onclick={() => (app.view = app.view === 'account' ? 'dashboard' : 'account')}>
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
      <button class="nav main" class:active={app.view === 'dashboard'} onclick={() => (app.view = 'dashboard')}>
        <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"
          ><rect x="3.5" y="3.5" width="7" height="7" rx="1.8" /><rect x="13.5" y="3.5" width="7" height="7" rx="1.8" /><rect
            x="3.5"
            y="13.5"
            width="7"
            height="7"
            rx="1.8"
          /><rect x="13.5" y="13.5" width="7" height="7" rx="1.8" /></svg
        >
        <span class="name">대시보드</span>
      </button>
      <button
        class="nav main"
        class:active={app.view === 'projects' || app.view === 'new-project'}
        onclick={() => (app.view = 'projects')}
      >
        <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"
          ><path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2.2h7a2 2 0 0 1 2 2v8.8a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z" /></svg
        >
        <span class="name">프로젝트</span>
      </button>

      {#if app.dist && inProject}
        <button class="section" class:active={app.view === 'project'} onclick={() => app.run(() => app.openDist(app.dist!.id))}>
          <span class="grow">{app.dist.name}</span>
          <span class="count">서버 {openServers.length}</span>
        </button>
        {#each openServers as s (s.id)}
          <button class="nav" class:active={app.view === 'server' && app.current?.id === s.id} onclick={() => app.run(() => app.open(s.id))}>
            <span class="badge">{s.name.slice(0, 1)}</span>
            <span class="nav-text">
              <span class="name">{s.name}</span>
              <span class="meta">{s.minecraft}</span>
            </span>
          </button>
        {/each}
        <button class="nav add" class:active={app.view === 'new-server'} onclick={() => (app.view = 'new-server')}>
          <span class="badge plus">+</span>
          <span class="name">서버 추가</span>
        </button>
      {/if}
    </aside>

    <main>
      {#if app.error}
        <div class="note danger top-error">{app.error}</div>
      {/if}
      {#if app.view === 'dashboard'}
        <Dashboard />
      {:else if app.view === 'projects'}
        <ProjectsPage />
      {:else if app.view === 'new-project'}
        <NewDist />
      {:else if app.view === 'project' && app.dist}
        <DistView />
      {:else if app.view === 'new-server' && app.dist}
        <NewProject />
      {:else if app.view === 'settings'}
        <AppSettings {version} />
      {:else if app.view === 'account'}
        <AccountPage />
      {:else if app.view === 'server' && app.current}
        <ProjectView />
      {/if}
    </main>
  </div>
</div>

<UpdateDialog />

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
    align-items: center;
    height: 100%;
    color: var(--text);
  }
  /* 로고를 눌러도 창을 끌 수 있게 */
  .brand :global(.wordmark) {
    pointer-events: none;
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
    white-space: nowrap;
    flex: none;
  }
  /* 탭 8개가 가장 좁은 창(900)에서도 한 줄에 들어간다 */
  @media (max-width: 1260px) {
    .topbar {
      grid-template-columns: auto minmax(0, 1fr) auto;
      gap: 10px;
    }
    .tabs {
      justify-content: center;
      gap: 2px;
    }
    .tab {
      padding: 7px 10px;
    }
  }
  @media (max-width: 1110px) {
    .tabs {
      gap: 0;
    }
    .tab {
      padding: 7px 6px;
      font-size: 13px;
    }
  }
  @media (max-width: 1000px) {
    .topbar {
      padding-left: 14px;
      gap: 6px;
    }
    .brand :global(.wordmark) {
      width: 125px;
      height: 20px;
    }
    .tab {
      padding: 7px 5px;
    }
    .account > span:last-child {
      display: none;
    }
    .right .account {
      padding-right: 6px;
    }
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
  .ver {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 30px;
    padding: 0 11px;
    border: none;
    border-radius: 999px;
    background: var(--glass);
    color: var(--muted);
    font-size: 12px;
    font-variant-numeric: tabular-nums;
  }
  .ver:hover {
    color: var(--text);
  }
  .ver.has {
    color: var(--text);
    box-shadow: inset 0 0 0 1px var(--accent);
  }
  .pulse {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--accent);
    animation: blink 1.2s ease-in-out infinite;
  }
  @keyframes blink {
    50% {
      opacity: 0.2;
      transform: scale(0.8);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .pulse {
      animation: none;
    }
  }
  .tip {
    position: absolute;
    top: calc(100% + 8px);
    right: 0;
    z-index: 50;
    width: max-content;
    max-width: 260px;
    padding: 6px 10px;
    border-radius: 8px;
    background: var(--solid);
    color: var(--text);
    box-shadow: var(--shadow-float);
    font-size: 12px;
    opacity: 0;
    pointer-events: none;
    transition: opacity 0.15s;
  }
  .ver:hover .tip,
  .ver:focus-visible .tip {
    opacity: 1;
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
    white-space: nowrap;
    flex: none;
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
  .nav.main {
    gap: 12px;
    padding: 9px 12px;
    color: var(--muted);
  }
  .nav.main.active {
    color: var(--text);
  }
  .nav.main .name {
    font-weight: 600;
  }
  .section {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 18px 0 4px;
    padding: 6px 10px;
    font-size: 12px;
    font-weight: 600;
    color: var(--muted);
    background: transparent;
    text-align: left;
    border-radius: 8px;
  }
  .section:hover:not(:disabled),
  .section.active {
    color: var(--text);
    background: var(--glass);
  }
  .section .count {
    font-weight: 500;
    opacity: 0.8;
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
