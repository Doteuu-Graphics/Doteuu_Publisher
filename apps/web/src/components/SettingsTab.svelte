<script lang="ts">
  import { call, hostKind, type Project, type Storage } from '../lib/api';
  import { app } from '../lib/state.svelte';
  import { github } from '../lib/github.svelte';
  import { onMount } from 'svelte';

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
    if (r.repo.private) checkMsg = { tone: 'danger', text: '비공개 저장소예요. 플레이어가 파일을 받을 수 없으니 공개 저장소를 쓰세요.' };
    else if (!r.repo.canPush) checkMsg = { tone: 'danger', text: '이 저장소에 쓸 권한이 없어요.' };
    else
      checkMsg = {
        tone: 'ok',
        text: `${r.repo.fullName} — 올릴 수 있어요. ${r.pages ? `Pages: ${r.pages}` : 'Pages는 처음 게시할 때 켜요(권한이 없으면 저장소 설정에서 직접 켜세요).'}`,
      };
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
    checkMsg = { tone: 'ok', text: `${r.owner}/${r.name}를 만들어 연결했어요.${r.pages ? ` Pages: ${r.pages}` : ''}` };
  }

  function saveStorage(on: boolean) {
    edit((d) => {
      d.storage = on ? { ...draft, owner: draft.owner.trim(), repo: draft.repo.trim(), branch: draft.branch.trim() || 'main', release: draft.release.trim() || 'dot-files' } : undefined;
    });
  }
</script>

<section class="card grid">
  <label class="field"><span>이름</span><input value={p.name} onchange={(e) => edit((d) => (d.name = e.currentTarget.value.trim()))} /></label>
  <label class="field"><span>식별자</span><input class="mono" value={p.id} disabled /></label>
  <label class="field wide">
    <span>설명 (런처에 보여요)</span>
    <input value={p.description ?? ''} onchange={(e) => edit((d) => (d.description = e.currentTarget.value.trim()))} />
  </label>
  <label class="field">
    <span>배포 버전 (게시할 때 명세에 적혀요)</span>
    <input value={p.version} onchange={(e) => edit((d) => (d.version = e.currentTarget.value.trim()))} />
  </label>
  <label class="field">
    <span>마인크래프트 버전</span>
    <input value={p.minecraft} onchange={(e) => edit((d) => (d.minecraft = e.currentTarget.value.trim()))} />
  </label>
  {#if p.loader}
    <label class="field">
      <span>{p.loader.type} 로더 버전</span>
      <input value={p.loader.version} onchange={(e) => edit((d) => (d.loader!.version = e.currentTarget.value.trim()))} />
    </label>
  {/if}
</section>

<section class="card grid">
  <label class="field">
    <span>접속 주소</span>
    <input value={p.address.host} onchange={(e) => edit((d) => (d.address.host = e.currentTarget.value.trim()))} />
  </label>
  <label class="field">
    <span>포트</span>
    <input value={p.address.port ?? ''} onchange={(e) => edit((d) => (d.address.port = num(e.currentTarget.value)))} />
  </label>
  {#if hostKind(p.address.host) === 'unreachable' || (p.bedrock && hostKind(p.bedrock.host) === 'unreachable')}
    <div class="note danger wide">집 안·이 PC에서만 닿는 주소예요(192.168.x.x, localhost 등). 바깥 플레이어는 접속할 수 없어요. 도메인이나 외부 주소를 적으세요.</div>
  {:else if hostKind(p.address.host) === 'publicIp' || (p.bedrock && hostKind(p.bedrock.host) === 'publicIp')}
    <div class="note warn wide">
      IP 주소는 공개 배포 파일(<span class="mono">distribution.json</span>)에 그대로 올라가 누구나 볼 수 있고, GitHub에 올리면 나중에 바꿔도 기록에 남아요. 집 공유기의
      주소라면 <strong>도메인</strong>(예: play.내도메인.com → 이 IP)을 쓰는 걸 권해요. IP가 바뀌어도 다시 게시할 필요가 없어요.
      <label class="row consent">
        <input type="checkbox" checked={!!p.allowIpAddress} onchange={(e) => edit((d) => (d.allowIpAddress = e.currentTarget.checked || undefined))} />
        알고 있어요. 이 IP를 공개해도 돼요.
      </label>
    </div>
  {/if}
  {#if p.bedrock}
    <label class="field">
      <span>베드락 주소</span>
      <input value={p.bedrock.host} onchange={(e) => edit((d) => (d.bedrock!.host = e.currentTarget.value.trim()))} />
    </label>
    <label class="field">
      <span>베드락 포트</span>
      <input value={p.bedrock.port ?? ''} onchange={(e) => edit((d) => (d.bedrock!.port = num(e.currentTarget.value)))} />
    </label>
  {/if}
  <label class="field wide">
    <span>배포 폴더 (프로젝트 폴더 기준 상대 경로 또는 절대 경로)</span>
    <input class="mono" value={p.publishDir} onchange={(e) => edit((d) => (d.publishDir = e.currentTarget.value.trim()))} />
  </label>
</section>

<section class="card">
  <h3>올릴 곳</h3>
  <p class="muted small">
    게시할 때 배포 폴더를 GitHub 공개 저장소에 올려요. <span class="mono">distribution.json</span>과 명세는 저장소(GitHub Pages)에, 직접 만든 파일·언어 팩은
    릴리스에 올라가요. 비워 두면 배포 폴더만 만들고, 웹 폴더에 직접 올리면 돼요.
  </p>
  {#if github.connected && github.repos}
    <div class="row">
      <select class="grow" value={p.storage ? `${p.storage.owner}/${p.storage.repo}` : ''} onchange={(e) => pickRepo(e.currentTarget.value)}>
        <option value="" disabled>내 저장소에서 고르기</option>
        {#each github.repos as r (r.fullName)}
          <option value={r.fullName}>{r.fullName}{r.dot ? ' · 도트 퍼블리셔' : ''}{r.private ? ' · 비공개' : ''}</option>
        {/each}
      </select>
    </div>
    <div class="row">
      <input class="mono grow" bind:value={createName} placeholder={`새 저장소 이름 (비우면 ${p.id}-dist)`} />
      <button onclick={createAndUse} disabled={app.busy}>새로 만들어 쓰기</button>
    </div>
    <p class="muted small">직접 적으려면 아래 칸을 쓰세요.</p>
  {:else if !github.connected}
    <p class="muted small">오른쪽 위 계정에서 GitHub를 연결하면 저장소를 고르거나 새로 만들 수 있어요.</p>
  {/if}
  <div class="grid">
    <label class="field"><span>소유자 (계정 또는 조직)</span><input class="mono" bind:value={draft.owner} placeholder="example-org" /></label>
    <label class="field"><span>저장소</span><input class="mono" bind:value={draft.repo} placeholder="dot-dist" /></label>
    <label class="field"><span>브랜치</span><input class="mono" bind:value={draft.branch} /></label>
    <label class="field"><span>릴리스 태그 (파일 보관)</span><input class="mono" bind:value={draft.release} /></label>
  </div>
  {#if checkMsg}<div class="note {checkMsg.tone}">{checkMsg.text}</div>{/if}
  <div class="row">
    <button onclick={checkRepo} disabled={app.busy || !draft.owner.trim() || !draft.repo.trim()}>저장소 확인</button>
    <span class="grow small muted">{p.storage ? `지금: GitHub ${p.storage.owner}/${p.storage.repo}` : '지금: 배포 폴더만'}</span>
    {#if p.storage}<button class="ghost danger" onclick={() => saveStorage(false)}>올리지 않기</button>{/if}
    <button class="primary" onclick={() => saveStorage(true)} disabled={!draft.owner.trim() || !draft.repo.trim()}>저장</button>
  </div>
  <p class="muted small">GitHub 계정은 오른쪽 위 계정에서 연결해요.</p>
</section>

<section class="card">
  <h3>선택 설치 묶음</h3>
  <p class="muted small">플레이어가 런처에서 켜고 끌 수 있는 묶음이에요 (예: 쉐이더).</p>
  {#each p.groups as g, i (g.id)}
    <div class="row group">
      <input value={g.name} onchange={(e) => edit((d) => (d.groups[i].name = e.currentTarget.value))} />
      <input
        class="grow"
        value={g.description ?? ''}
        placeholder="설명"
        onchange={(e) => edit((d) => (d.groups[i].description = e.currentTarget.value))}
      />
      <label class="row small">
        <input type="checkbox" checked={g.default} onchange={(e) => edit((d) => (d.groups[i].default = e.currentTarget.checked))} /> 처음부터
        켜기
      </label>
      <button
        class="ghost danger"
        disabled={p.items.some((it) => it.placements.some((x) => x.group === g.id))}
        title="쓰는 항목이 있으면 뺄 수 없어요"
        onclick={() => edit((d) => d.groups.splice(i, 1))}>빼기</button
      >
    </div>
  {/each}
  <div class="row">
    <input class="mono" bind:value={newGroup} placeholder="새 묶음 식별자 (예: hd-textures)" />
    <button
      disabled={!newGroup.trim()}
      onclick={() => {
        const id = newGroup.trim();
        edit((d) => d.groups.push({ id, name: id, default: false }));
        newGroup = '';
      }}>더하기</button
    >
  </div>
</section>

<style>
  section {
    margin-bottom: 12px;
  }
  .grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
  }
  .wide {
    grid-column: 1 / -1;
  }
  .consent {
    margin-top: 8px;
    color: var(--text);
  }
  .group {
    margin: 8px 0;
  }
  p {
    margin: 4px 0 10px;
  }
</style>
