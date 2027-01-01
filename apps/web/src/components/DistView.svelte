<script lang="ts">
  // 프로젝트 화면: 서버 목록(런처에 보일 순서) · 게시 · 설정(올릴 곳)
  import { call } from '../lib/api';
  import { app } from '../lib/state.svelte';
  import PublishTab from './PublishTab.svelte';
  import DistSettings from './DistSettings.svelte';
  import WorkBar from './WorkBar.svelte';
  import { work } from '../lib/work.svelte';

  const d = $derived(app.dist!);
  const servers = $derived(app.dists.find((x) => x.id === d.id)?.servers ?? []);
  const repo = $derived(d.storage ? `${d.storage.owner}/${d.storage.repo}` : '이 PC의 배포 폴더');

  /** 서버 복제: 아이디는 `<원래>-copy`, 겹치면 숫자를 붙인다 */
  async function duplicate(id: string, name: string) {
    const taken = new Set(app.dists.flatMap((x) => x.servers.map((s) => s.id)));
    const base = `${id}`.slice(0, 56) + '-copy';
    let newId = base;
    for (let n = 2; taken.has(newId); n++) newId = `${base}-${n}`;
    await app.run(async () => {
      await call('projects.duplicate', { distId: d.id, projectId: id, newId, newName: `${name} 사본` });
      await app.loadList();
      await app.openDist(d.id);
    });
  }

  async function remove(id: string, name: string) {
    if (!confirm(`${name} 서버를 이 프로젝트에서 빼고 휴지통으로 옮길까요?
데이터 폴더의 trash 안에 남아 있어 되살릴 수 있어요. 이미 게시한 배포는 다음 게시 때 바뀌어요.`)) return;
    await app.run(async () => {
      await call('projects.delete', { distId: d.id, projectId: id });
      await app.loadList();
      await app.openDist(d.id);
    });
  }

  /** 다른 프로젝트로 옮기기: 서버 폴더(모드·공지·한글화)는 그대로, 두 프로젝트의 런처 목록은 다음 게시 때 바뀐다 */
  let moving = $state<string | null>(null);
  let moveTo = $state('');
  const others = $derived(app.dists.filter((x) => x.id !== d.id));

  function startMove(id: string) {
    moving = moving === id ? null : id;
    moveTo = others[0]?.id ?? '';
  }

  async function moveServer(id: string, name: string) {
    const to = others.find((x) => x.id === moveTo);
    if (!to) return;
    if (!confirm(`${name} 서버를 ${to.name} 프로젝트로 옮길까요?
모드·플러그인·공지·한글화는 그대로 따라가요. 두 프로젝트 모두 다시 게시해야 런처 목록이 바뀌어요.`)) return;
    await app.run(async () => {
      await call('projects.move', { projectId: id, toDistId: to.id });
      moving = null;
      await app.loadList();
      await app.openDist(d.id);
    });
  }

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

{#key `${d.id} ${work.taken}`}
  {#if d.work}{#key d.work.repo}<WorkBar />{/key}{/if}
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
          <button
            class="icon-btn"
            class:on={moving === s.id}
            title={others.length ? '다른 프로젝트로 옮기기' : '옮겨 갈 다른 프로젝트가 없어요'}
            disabled={app.busy || !others.length}
            onclick={() => startMove(s.id)}
          >
            <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h14M13 6l6 6-6 6" /></svg>
          </button>
          <button class="icon-btn" title="복제" disabled={app.busy} onclick={() => duplicate(s.id, s.name)}>
            <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><rect x="8" y="8" width="12" height="12" rx="2" /><path d="M16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h2" /></svg>
          </button>
          <button class="icon-btn" title="휴지통으로" disabled={app.busy} onclick={() => remove(s.id, s.name)}>
            <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3" /></svg>
          </button>
        </div>
        {#if moving === s.id}
          <div class="item-row move-row">
            <div class="text">
              <span class="title">옮겨 갈 프로젝트</span>
              <span class="desc">두 프로젝트 모두 다시 게시하면 런처에 반영돼요</span>
            </div>
            <select bind:value={moveTo}>
              {#each others as o (o.id)}<option value={o.id}>{o.name}</option>{/each}
            </select>
            <button class="primary" disabled={app.busy || !moveTo} onclick={() => moveServer(s.id, s.name)}>옮기기</button>
            <button disabled={app.busy} onclick={() => (moving = null)}>취소</button>
          </div>
        {/if}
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
  .icon-btn.on {
    color: var(--accent-ink);
    background: var(--accent-soft);
  }
  .move-row {
    background: var(--surface-2);
  }
  .move-row .text {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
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
