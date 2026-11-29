<script lang="ts">
  // 첫 화면: 프로젝트·서버 수, GitHub 연결, 프로젝트 바로 가기
  import { onMount } from 'svelte';
  import { app } from '../lib/state.svelte';
  import { github } from '../lib/github.svelte';

  onMount(() => app.run(() => github.status()));

  const serverCount = $derived(app.dists.reduce((n, d) => n + d.servers.length, 0));
  const itemCount = $derived(app.dists.reduce((n, d) => n + d.servers.reduce((m, s) => m + s.items, 0), 0));
</script>

<div class="wrap">
  <h1>대시보드</h1>

  <div class="tiles">
    <button class="tile glass" onclick={() => (app.view = 'projects')}>
      <span class="label">프로젝트</span>
      <span class="value">{app.dists.length}</span>
    </button>
    <div class="tile glass">
      <span class="label">서버</span>
      <span class="value">{serverCount}</span>
    </div>
    <div class="tile glass">
      <span class="label">모드·플러그인·파일</span>
      <span class="value">{itemCount}</span>
    </div>
    <button class="tile glass" onclick={() => (app.view = 'account')}>
      <span class="label">GitHub</span>
      <span class="value small-value" class:off={!github.connected}>{github.connected ? (github.login ?? '연결됨') : '연결 안 됨'}</span>
    </button>
  </div>

  <div class="section-title">
    <span class="grow">프로젝트</span>
    <button class="ghost" onclick={() => (app.view = 'new-project')}>+ 새 프로젝트</button>
  </div>
  {#if app.dists.length === 0}
    <div class="empty">
      <strong>첫 프로젝트를 만들어 보세요</strong>
      <p>프로젝트 하나가 런처 하나의 서버 목록이 돼요. 그 안에 서버를 여러 개 넣을 수 있어요.</p>
      <button class="primary" onclick={() => (app.view = 'new-project')}>새 프로젝트</button>
    </div>
  {:else}
    <div class="cards">
      {#each app.dists as d (d.id)}
        <button class="card-btn glass" onclick={() => app.run(() => app.openDist(d.id))}>
          <span class="top">
            <span class="badge">{d.name.slice(0, 1)}</span>
            <span class="text">
              <span class="title">{d.name}</span>
              <span class="desc">{d.repository ?? '이 PC의 배포 폴더'}</span>
            </span>
          </span>
          <span class="servers">
            {#each d.servers.slice(0, 4) as s (s.id)}<span class="chip">{s.name}</span>{/each}
            {#if d.servers.length > 4}<span class="chip">+{d.servers.length - 4}</span>{/if}
            {#if d.servers.length === 0}<span class="muted small">서버 없음</span>{/if}
          </span>
        </button>
      {/each}
    </div>
  {/if}
</div>

<style>
  .wrap {
    max-width: 980px;
  }
  h1 {
    margin: 4px 0 20px;
  }
  .tiles {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: 12px;
  }
  .tile {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 4px;
    padding: 16px 18px;
    border-radius: 16px;
    text-align: left;
  }
  button.tile:hover:not(:disabled) {
    background: var(--surface-2);
  }
  .label {
    font-size: 13px;
    color: var(--muted);
  }
  .value {
    font-size: 28px;
    font-weight: 700;
    letter-spacing: -0.02em;
    font-variant-numeric: tabular-nums;
  }
  .small-value {
    font-size: 17px;
    padding-top: 8px;
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .small-value.off {
    color: var(--muted);
  }
  .cards {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(280px, 1fr));
    gap: 12px;
  }
  .card-btn {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 16px;
    border-radius: 16px;
    text-align: left;
  }
  .card-btn:hover:not(:disabled) {
    background: var(--surface-2);
  }
  .top {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .badge {
    width: 40px;
    height: 40px;
    flex: none;
    border-radius: 12px;
    display: grid;
    place-items: center;
    font-weight: 700;
    background: var(--accent-soft);
    color: var(--accent-ink);
  }
  .text {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .title {
    font-weight: 650;
    font-size: 15.5px;
  }
  .desc {
    font-size: 12.5px;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .servers {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    padding: 40px 20px;
  }
  .empty strong {
    color: var(--text);
  }
  .empty p {
    margin: 0;
  }
</style>
