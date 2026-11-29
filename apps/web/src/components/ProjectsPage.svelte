<script lang="ts">
  // 프로젝트 목록. 프로젝트 하나 = 런처 하나가 읽는 배포(distribution.json) 하나
  import { app } from '../lib/state.svelte';
</script>

<div class="wrap">
  <div class="head">
    <h1 class="grow">프로젝트</h1>
    <button class="ghost" title="다른 PC나 다시 설치하기 전에 게시한 프로젝트" onclick={() => (app.view = 'account')}>저장소에서 가져오기</button>
    <button class="primary" onclick={() => (app.view = 'new-project')}>새 프로젝트</button>
  </div>
  <p class="lead muted">프로젝트 하나가 런처 하나의 서버 목록이에요. 서버는 프로젝트 안에 여러 개 둘 수 있어요.</p>

  <div class="group">
    {#each app.dists as d (d.id)}
      <button class="item-row" onclick={() => app.run(() => app.openDist(d.id))}>
        <span class="badge">{d.name.slice(0, 1)}</span>
        <span class="text">
          <span class="title">{d.name}</span>
          <span class="desc">
            서버 {d.servers.length}{d.servers.length ? ` · ${d.servers.map((s) => s.name).join(', ')}` : ''}
          </span>
        </span>
        <span class="repo">{d.repository ?? '이 PC'}</span>
        <svg class="chev" viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"
          ><path d="m9 6 6 6-6 6" /></svg
        >
      </button>
    {:else}
      <div class="item-row muted">아직 프로젝트가 없어요.</div>
    {/each}
  </div>
</div>

<style>
  .wrap {
    max-width: 860px;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 4px 0 4px;
  }
  .lead {
    margin: 0 0 20px;
    font-size: 13.5px;
  }
  button.item-row {
    text-align: left;
    width: 100%;
  }
  button.item-row:hover:not(:disabled) {
    background: var(--surface-2);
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
  .repo {
    font-size: 12.5px;
    color: var(--muted);
    font-family: var(--mono);
  }
  .chev {
    color: var(--muted);
    flex: none;
  }
</style>
