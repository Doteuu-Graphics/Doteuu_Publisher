<script lang="ts">
  // 프로젝트 화면: 서버 목록(런처에 보일 순서) · 게시 · 설정(올릴 곳)
  import { app } from '../lib/state.svelte';
  import PublishTab from './PublishTab.svelte';
  import DistSettings from './DistSettings.svelte';

  const d = $derived(app.dist!);
  const servers = $derived(app.dists.find((x) => x.id === d.id)?.servers ?? []);
  const repo = $derived(d.storage ? `${d.storage.owner}/${d.storage.repo}` : '이 PC의 배포 폴더');

  function move(i: number, by: number) {
    const list = [...d.servers];
    const j = i + by;
    if (j < 0 || j >= list.length) return;
    [list[i], list[j]] = [list[j], list[i]];
    app.saveDist({ ...d, servers: list });
  }
</script>

<header>
  <h1>{d.name}</h1>
  <div class="muted meta">서버 {servers.length} · {repo}</div>
</header>

{#key d.id}
  {#if app.projectTab === 'servers'}
    <div class="section-title">
      <span class="grow">런처에 보일 서버</span>
      <span class="hint" title="위에서부터 런처의 서버 목록 순서예요">순서대로</span>
    </div>
    <div class="group">
      {#each servers as s, i (s.id)}
        <div class="item-row">
          <button class="open" onclick={() => app.run(() => app.open(s.id))}>
            <span class="badge">{s.name.slice(0, 1)}</span>
            <span class="text">
              <span class="title">{s.name}</span>
              <span class="desc">{s.minecraft} · 서버 프로그램 {s.servers} · 항목 {s.items}</span>
            </span>
          </button>
          <button class="icon-btn" title="위로" disabled={i === 0} onclick={() => move(i, -1)}>
            <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="m6 15 6-6 6 6" /></svg>
          </button>
          <button class="icon-btn" title="아래로" disabled={i === servers.length - 1} onclick={() => move(i, 1)}>
            <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="m6 9 6 6 6-6" /></svg>
          </button>
        </div>
      {/each}
      <button class="item-row add" onclick={() => (app.view = 'new-server')}>
        <span class="badge plus">+</span>
        <span class="text"><span class="title">서버 추가</span></span>
      </button>
    </div>
  {:else if app.projectTab === 'publish'}
    <PublishTab />
  {:else}
    <DistSettings />
  {/if}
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
  .hint {
    font-weight: 400;
    cursor: help;
  }
  .open {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 0;
    background: transparent;
    text-align: left;
  }
  .open:hover:not(:disabled) {
    background: transparent;
  }
  .open:hover .title {
    color: var(--accent-ink);
  }
  .open .text {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }
  .badge {
    width: 36px;
    height: 36px;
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
  button.add {
    width: 100%;
    text-align: left;
  }
  button.add:hover:not(:disabled) {
    background: var(--surface-2);
  }
  button.add .title {
    color: var(--muted);
    font-weight: 500;
  }
</style>
