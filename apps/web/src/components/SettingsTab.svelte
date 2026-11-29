<script lang="ts">
  import { call, hostKind, type Project, type Storage } from '../lib/api';
  import { app } from '../lib/state.svelte';
  import { github } from '../lib/github.svelte';
  import { onMount } from 'svelte';
  import LauncherLook from './LauncherLook.svelte';

  const p = $derived(app.current!);

  function edit(f: (d: Project) => void) {
    const d = $state.snapshot(p) as Project;
    f(d);
    app.save(d);
  }

  const num = (s: string) => (s.trim() ? Number(s) : undefined);
  let newGroup = $state('');

  // ---- 올릴 곳 ----
  let draft = $state<Storage>({ kind: 'github', owner: '', repo: '', branch: 'main', release: 'dot-files' });
  let checkMsg = $state<{ tone: 'ok' | 'warn' | 'danger'; text: string } | null>(null);
  $effect(() => {
    if (p.storage) draft = { ...p.storage };
  });

  async function checkRepo() {
    checkMsg = null;
    const r = await app.run(() =>
      call<{ repo: { fullName: string; private: boolean; canPush: boolean; defaultBranch: string }; pages?: string }>('github.checkRepo', {
        owner: draft.owner.trim(),
        repo: draft.repo.trim(),
      }),
    );
    if (!r) return;
    if (r.repo.private) checkMsg = { tone: 'danger', text: '비공개 저장소예요. 플레이어가 파일을 받으려면 공개 저장소여야 해요.' };
    else if (!r.repo.canPush) checkMsg = { tone: 'danger', text: '이 저장소에 쓸 권한이 없어요.' };
    else checkMsg = { tone: 'ok', text: `${r.repo.fullName}에 올릴 수 있어요.${r.pages ? ` Pages: ${r.pages}` : ''}` };
  }

  onMount(async () => {
    await app.run(() => github.status());
    if (github.connected && !github.repos) await app.run(() => github.loadRepos());
  });

  function pickRepo(fullName: string) {
    const r = github.repos?.find((x) => x.fullName === fullName);
    if (!r) return;
    draft = { ...draft, owner: r.owner, repo: r.name, branch: r.defaultBranch };
    saveStorage(true);
  }

  let createName = $state('');
  async function createAndUse() {
    const name = (createName || `${p.id}-dist`).trim();
    const r = await app.run(() => github.create(name));
    if (!r) return;
    draft = { ...draft, owner: r.owner, repo: r.name, branch: 'main' };
    saveStorage(true);
    checkMsg = { tone: 'ok', text: `${r.owner}/${r.name}를 만들어 연결했어요.` };
  }

  function saveStorage(on: boolean) {
    edit((d) => {
      d.storage = on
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

  const kind = $derived(
    hostKind(p.address.host) === 'unreachable' || (p.bedrock && hostKind(p.bedrock.host) === 'unreachable')
      ? 'unreachable'
      : hostKind(p.address.host) === 'publicIp' || (p.bedrock && hostKind(p.bedrock.host) === 'publicIp')
        ? 'publicIp'
        : 'name',
  );
</script>

<div class="section-title"><span class="grow">기본</span><span class="mono id" title="식별자">{p.id}</span></div>
<div class="group">
  <div class="item-row">
    <div class="text"><span class="title">이름</span></div>
    <input value={p.name} onchange={(e) => edit((d) => (d.name = e.currentTarget.value.trim()))} />
  </div>
  <div class="item-row">
    <div class="text"><span class="title">설명</span><span class="desc">런처에 보여요</span></div>
    <input class="wide" value={p.description ?? ''} onchange={(e) => edit((d) => (d.description = e.currentTarget.value.trim()))} />
  </div>
  <div class="item-row">
    <div class="text"><span class="title">배포 버전</span></div>
    <input value={p.version} onchange={(e) => edit((d) => (d.version = e.currentTarget.value.trim()))} />
  </div>
  <div class="item-row">
    <div class="text"><span class="title">마인크래프트</span></div>
    <input value={p.minecraft} onchange={(e) => edit((d) => (d.minecraft = e.currentTarget.value.trim()))} />
  </div>
  {#if p.loader}
    <div class="item-row">
      <div class="text"><span class="title">{p.loader.type} 로더</span></div>
      <input value={p.loader.version} onchange={(e) => edit((d) => (d.loader!.version = e.currentTarget.value.trim()))} />
    </div>
  {/if}
</div>

<div class="section-title">접속</div>
<div class="group">
  <div class="item-row">
    <div class="text"><span class="title">자바 주소</span></div>
    <input value={p.address.host} onchange={(e) => edit((d) => (d.address.host = e.currentTarget.value.trim()))} />
    <input class="port" placeholder="25565" value={p.address.port ?? ''} onchange={(e) => edit((d) => (d.address.port = num(e.currentTarget.value)))} />
  </div>
  {#if p.bedrock}
    <div class="item-row">
      <div class="text"><span class="title">베드락 주소</span></div>
      <input value={p.bedrock.host} onchange={(e) => edit((d) => (d.bedrock!.host = e.currentTarget.value.trim()))} />
      <input class="port" placeholder="19132" value={p.bedrock.port ?? ''} onchange={(e) => edit((d) => (d.bedrock!.port = num(e.currentTarget.value)))} />
    </div>
  {/if}
</div>
{#if kind === 'unreachable'}
  <div class="note danger gap">이 PC나 집 안에서만 닿는 주소예요. 도메인이나 외부 주소를 적으세요.</div>
{:else if kind === 'publicIp'}
  <div
    class="note warn gap"
    title="IP는 공개 배포 파일에 그대로 올라가고, GitHub에 올리면 나중에 바꿔도 기록에 남아요. 도메인(예: play.내도메인.com)을 쓰면 IP가 바뀌어도 다시 게시할 필요가 없어요."
  >
    <label class="row">
      <input type="checkbox" checked={!!p.allowIpAddress} onchange={(e) => edit((d) => (d.allowIpAddress = e.currentTarget.checked || undefined))} />
      <span>IP 주소가 공개돼요. 도메인을 권해요 — 그래도 이 IP를 쓸게요</span>
    </label>
  </div>
{/if}

<LauncherLook />

<div class="section-title">
  <span class="grow">올릴 곳</span>
  <span class="status">{p.storage ? `${p.storage.owner}/${p.storage.repo}` : '이 PC의 배포 폴더만'}</span>
</div>
<div class="group">
  {#if github.connected && github.repos}
    <div class="item-row">
      <div class="text"><span class="title">GitHub 저장소</span><span class="desc">공개 저장소에 올리고 Pages로 나눠 줘요</span></div>
      <select class="wide" value={p.storage ? `${p.storage.owner}/${p.storage.repo}` : ''} onchange={(e) => pickRepo(e.currentTarget.value)}>
        <option value="" disabled>저장소 고르기</option>
        {#each github.repos as r (r.fullName)}
          <option value={r.fullName}>{r.fullName}{r.private ? ' (비공개)' : ''}</option>
        {/each}
      </select>
    </div>
    <div class="item-row">
      <div class="text"><span class="title">새 저장소</span></div>
      <input class="mono" bind:value={createName} placeholder={`${p.id}-dist`} />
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
    <input class="mono wide" value={p.publishDir} title="프로젝트 폴더 기준 상대 경로 또는 절대 경로" onchange={(e) => edit((d) => (d.publishDir = e.currentTarget.value.trim()))} />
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
      {#if p.storage}<button class="ghost danger" onclick={() => saveStorage(false)}>올리지 않기</button>{/if}
      <button onclick={checkRepo} disabled={app.busy || !draft.owner.trim() || !draft.repo.trim()}>확인</button>
      <button class="primary" onclick={() => saveStorage(true)} disabled={!draft.owner.trim() || !draft.repo.trim()}>저장</button>
    </div>
  </div>
</details>

<div class="section-title" title="플레이어가 런처에서 켜고 끌 수 있는 묶음이에요 (예: 쉐이더)">선택 설치 묶음</div>
<div class="group">
  {#each p.groups as g, i (g.id)}
    <div class="item-row">
      <input class="name" value={g.name} onchange={(e) => edit((d) => (d.groups[i].name = e.currentTarget.value))} />
      <input class="grow-input" value={g.description ?? ''} placeholder="설명" onchange={(e) => edit((d) => (d.groups[i].description = e.currentTarget.value))} />
      <input
        type="checkbox"
        class="switch"
        title="처음부터 켜기"
        checked={g.default}
        onchange={(e) => edit((d) => (d.groups[i].default = e.currentTarget.checked))}
      />
      <button
        class="icon-btn danger"
        disabled={p.items.some((it) => it.placements.some((x) => x.group === g.id))}
        title="빼기 (쓰는 항목이 있으면 뺄 수 없어요)"
        onclick={() => edit((d) => d.groups.splice(i, 1))}
      >
        <svg viewBox="0 0 12 12" width="11" height="11"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7" stroke="currentColor" stroke-width="1.4" /></svg>
      </button>
    </div>
  {/each}
  <div class="item-row">
    <input class="mono grow-input" bind:value={newGroup} placeholder="새 묶음 식별자 (예: shaders)" />
    <button
      disabled={!newGroup.trim()}
      onclick={() => {
        const id = newGroup.trim();
        edit((d) => d.groups.push({ id, name: id, default: false }));
        newGroup = '';
      }}>더하기</button
    >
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
  .item-row input.port {
    width: 90px;
  }
  .item-row input.name {
    width: 160px;
  }
  .item-row input.grow-input {
    flex: 1;
    width: auto;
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
