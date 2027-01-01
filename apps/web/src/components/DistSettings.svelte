<script lang="ts">
  // 프로젝트 설정: 이름, 올릴 곳(GitHub 저장소), 배포 폴더
  import { onMount } from 'svelte';
  import { call, type Dist, type Storage } from '../lib/api';
  import { app } from '../lib/state.svelte';
  import { github } from '../lib/github.svelte';
  import WorkSettings from './WorkSettings.svelte';

  const d = $derived(app.dist!);

  function edit(f: (x: Dist) => void) {
    const x = $state.snapshot(d) as Dist;
    f(x);
    app.saveDist(x);
  }

  let draft = $state<Storage>({ kind: 'github', owner: '', repo: '', branch: 'main', release: 'dot-files' });
  let checkMsg = $state<{ tone: 'ok' | 'warn' | 'danger'; text: string } | null>(null);
  $effect(() => {
    if (d.storage) draft = { ...d.storage };
  });

  onMount(async () => {
    await app.run(() => github.status());
    if (github.connected && !github.repos) await app.run(() => github.loadRepos());
  });

  function saveStorage(on: boolean) {
    edit((x) => {
      x.storage = on
        ? {
            ...draft,
            owner: draft.owner.trim(),
            repo: draft.repo.trim(),
            branch: draft.branch.trim() || 'main',
            release: draft.release.trim() || 'dot-files',
          }
        : undefined;
    });
  }

  function pickRepo(fullName: string) {
    const r = github.repos?.find((x) => x.fullName === fullName);
    if (!r) return;
    draft = { ...draft, owner: r.owner, repo: r.name, branch: r.defaultBranch };
    saveStorage(true);
  }

  let createName = $state('');
  async function createAndUse() {
    const name = (createName || `${d.id}-dist`).trim();
    const r = await app.run(() => github.create(name));
    if (!r) return;
    draft = { ...draft, owner: r.owner, repo: r.name, branch: 'main' };
    saveStorage(true);
    checkMsg = { tone: 'ok', text: `${r.owner}/${r.name}를 만들어 연결했어요.` };
  }

  async function removeProject() {
    if (!confirm(`${d.name} 프로젝트와 서버 ${d.servers.length}개를 휴지통으로 옮길까요?
데이터 폴더의 trash 안에 남아 있어 되살릴 수 있어요. GitHub에 이미 올린 배포는 지우지 않아요.`)) return;
    await app.run(async () => {
      await call('dists.delete', { distId: d.id });
      await app.loadList();
      app.dist = null;
      app.view = 'projects';
    });
  }

  async function checkRepo() {
    checkMsg = null;
    const r = await app.run(() =>
      call<{ repo: { fullName: string; private: boolean; canPush: boolean }; pages?: string }>('github.checkRepo', {
        owner: draft.owner.trim(),
        repo: draft.repo.trim(),
      }),
    );
    if (!r) return;
    if (r.repo.private) checkMsg = { tone: 'danger', text: '비공개 저장소예요. 플레이어가 파일을 받으려면 공개 저장소여야 해요.' };
    else if (!r.repo.canPush) checkMsg = { tone: 'danger', text: '이 저장소에 쓸 권한이 없어요.' };
    else checkMsg = { tone: 'ok', text: `${r.repo.fullName}에 올릴 수 있어요.${r.pages ? ` Pages: ${r.pages}` : ''}` };
  }
</script>

<div class="section-title"><span class="grow">기본</span><span class="mono id" title="식별자">{d.id}</span></div>
<div class="group">
  <div class="item-row">
    <div class="text"><span class="title">이름</span></div>
    <input value={d.name} onchange={(e) => edit((x) => (x.name = e.currentTarget.value.trim()))} />
  </div>
</div>

<div class="section-title">
  <span class="grow">올릴 곳</span>
  <span class="status">{d.storage ? `${d.storage.owner}/${d.storage.repo}` : '이 PC의 배포 폴더만'}</span>
</div>
<div class="group">
  {#if github.connected && github.repos}
    <div class="item-row">
      <div class="text"><span class="title">GitHub 저장소</span><span class="desc">공개 저장소에 올리고 Pages로 나눠 줘요</span></div>
      <select class="wide" value={d.storage ? `${d.storage.owner}/${d.storage.repo}` : ''} onchange={(e) => pickRepo(e.currentTarget.value)}>
        <option value="" disabled>저장소 고르기</option>
        {#each github.repos as r (r.fullName)}
          <option value={r.fullName}>{r.fullName}{r.private ? ' (비공개)' : ''}</option>
        {/each}
      </select>
    </div>
    <div class="item-row">
      <div class="text"><span class="title">새 저장소</span></div>
      <input class="mono" bind:value={createName} placeholder={`${d.id}-dist`} />
      <button onclick={createAndUse} disabled={app.busy}>만들어 쓰기</button>
    </div>
  {:else if !github.connected}
    <div class="item-row">
      <div class="text"><span class="title">GitHub</span><span class="desc">연결하면 저장소를 고르거나 만들 수 있어요</span></div>
      <button class="primary" onclick={() => (app.view = 'account')}>연결하기</button>
    </div>
  {/if}
  <div class="item-row">
    <div class="text"><span class="title">배포 폴더</span></div>
    <input
      class="mono wide"
      value={d.publishDir}
      title="프로젝트 폴더 기준 상대 경로 또는 절대 경로"
      onchange={(e) => edit((x) => (x.publishDir = e.currentTarget.value.trim()))}
    />
  </div>
</div>
{#if checkMsg}<div class="note {checkMsg.tone} gap">{checkMsg.text}</div>{/if}
<details class="more">
  <summary>직접 적기</summary>
  <div class="group">
    <div class="item-row"><div class="text"><span class="title">소유자</span></div><input class="mono" bind:value={draft.owner} placeholder="example-org" /></div>
    <div class="item-row"><div class="text"><span class="title">저장소</span></div><input class="mono" bind:value={draft.repo} placeholder="dot-dist" /></div>
    <div class="item-row"><div class="text"><span class="title">브랜치</span></div><input class="mono" bind:value={draft.branch} /></div>
    <div class="item-row"><div class="text"><span class="title">릴리스 태그</span></div><input class="mono" bind:value={draft.release} /></div>
    <div class="item-row">
      <span class="grow"></span>
      {#if d.storage}<button class="ghost danger" onclick={() => saveStorage(false)}>올리지 않기</button>{/if}
      <button onclick={checkRepo} disabled={app.busy || !draft.owner.trim() || !draft.repo.trim()}>확인</button>
      <button class="primary" onclick={() => saveStorage(true)} disabled={!draft.owner.trim() || !draft.repo.trim()}>저장</button>
    </div>
  </div>
</details>

<WorkSettings />

<div class="section-title">프로젝트 지우기</div>
<div class="group">
  <div class="item-row">
    <div class="text"><span class="title">휴지통으로 옮기기</span><span class="desc">이 프로젝트와 서버들을 데이터 폴더의 trash로 옮겨요</span></div>
    <button class="ghost danger" disabled={app.busy} onclick={removeProject}>지우기</button>
  </div>
</div>

<style>
  .id,
  .status {
    font-size: 12px;
    font-weight: 400;
  }
  .item-row input.wide,
  .item-row select.wide {
    width: 320px;
  }
  .gap {
    margin-top: 8px;
  }
  .more {
    margin-top: 8px;
  }
  .more summary {
    cursor: pointer;
    font-size: 13px;
    color: var(--muted);
    padding: 4px 2px;
    width: max-content;
  }
  .more .group {
    margin-top: 6px;
  }
</style>
