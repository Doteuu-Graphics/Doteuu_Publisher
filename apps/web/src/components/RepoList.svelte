<script lang="ts">
  // 배포 저장소: 내 저장소 목록, 새로 만들기, 저장소에 보관된 프로젝트 가져오기(다시 설치한 경우)
  import { onMount } from 'svelte';
  import { call, type Dist } from '../lib/api';
  import { github, type RemoteProject, type RepoSummary } from '../lib/github.svelte';
  import { app } from '../lib/state.svelte';
  import { when, type WorkProject } from '../lib/work.svelte';

  let newName = $state('dot-dist');
  let created = $state<string | null>(null);
  let open = $state<string | null>(null);
  /** 비공개 작업 저장소에 저장된 프로젝트 */
  let saved = $state<WorkProject[] | null>(null);
  let remote = $state<{ branch: string; projects: RemoteProject[] } | null>(null);

  onMount(() => app.run(() => github.loadRepos()));

  async function create() {
    created = null;
    const r = await app.run(() => github.create(newName.trim()));
    if (r) created = `${r.owner}/${r.name}를 만들었어요.`;
  }

  async function look(r: RepoSummary) {
    if (open === r.fullName) {
      open = null;
      return;
    }
    open = r.fullName;
    remote = null;
    saved = null;
    if (r.private) {
      saved = (await app.run(() => call<WorkProject[]>('work.list', { owner: r.owner, repo: r.name }))) ?? [];
      return;
    }
    remote = (await app.run(() => call<{ branch: string; projects: RemoteProject[] }>('github.remoteProjects', { owner: r.owner, repo: r.name }))) ?? null;
  }

  async function bringWork(r: RepoSummary, id: string) {
    const ok = await app.run(async () => {
      await call('work.bring', { owner: r.owner, repo: r.name, distId: id });
      return true;
    });
    if (ok) {
      await app.loadList();
      await app.openDist(id);
    }
  }

  async function bring(r: RepoSummary, id: string) {
    const d = await app.run(() =>
      call<Dist>('github.importProject', { owner: r.owner, repo: r.name, branch: remote?.branch ?? r.defaultBranch, id }),
    );
    if (d) {
      await app.loadList();
      await app.openDist(d.id);
    }
  }
</script>

<div
  class="section-title"
  title="공개 저장소에는 게시하고, 비공개 저장소에는 작업을 저장해요. 어느 쪽에서든 보관된 프로젝트를 이 PC로 가져올 수 있어요."
>
  내 저장소
</div>
<div class="group">
  {#if github.repos === null}
    <div class="item-row"><span class="muted">불러오는 중…</span></div>
  {:else}
    {#each github.repos as r (r.fullName)}
      <div class="repo">
        <div class="item-row">
          <div class="text">
            <span class="title mono">{r.fullName}</span>
          </div>
          {#if r.dot}<span class="chip accent">도트</span>{/if}
          {#if r.private}<span class="chip warn">비공개</span>{/if}
          <button class="ghost" onclick={() => look(r)}>{open === r.fullName ? '닫기' : '프로젝트'}</button>
        </div>
        {#if open === r.fullName}
          <div class="projects">
            {#if saved}
              {#each saved as p (p.id)}
                <div class="row">
                  <span class="grow">{p.name} <span class="muted small">· 서버 {p.servers.join(', ') || '없음'} · {when(p.savedAt)} 저장</span></span>
                  {#if p.here}
                    <span class="chip" title="프로젝트 설정의 작업 저장소에서 이 저장소를 고르면 어느 쪽을 쓸지 정할 수 있어요">이 PC에 있음</span>
                  {:else}
                    <button class="primary" onclick={() => bringWork(r, p.id)} disabled={app.busy}>받아서 이어 하기</button>
                  {/if}
                </div>
              {:else}
                <span class="muted small">저장된 작업이 없어요.</span>
              {/each}
            {:else if !remote}
              <span class="muted small">살펴보는 중…</span>
            {:else if remote.projects.length === 0}
              <span class="muted small">보관된 프로젝트가 없어요.</span>
            {:else}
              {#each remote.projects as p (p.id)}
                <div class="row">
                  <span class="grow">{p.name} <span class="muted small">· 서버 {p.servers.map((s) => s.name).join(', ') || '없음'}</span></span>
                  {#if p.here}
                    <span class="chip">이 PC에 있음</span>
                  {:else}
                    <button class="primary" onclick={() => bring(r, p.id)} disabled={app.busy}>가져오기</button>
                  {/if}
                </div>
              {/each}
            {/if}
          </div>
        {/if}
      </div>
    {/each}
    <div class="repo">
      <div class="item-row">
        <input class="mono grow-input" bind:value={newName} placeholder="새 저장소 이름" />
        <button onclick={create} disabled={app.busy || !newName.trim()}>새로 만들기</button>
      </div>
    </div>
  {/if}
</div>
{#if created}<div class="note ok gap">{created}</div>{/if}

<style>
  .repo + .repo {
    border-top: 1px solid var(--separator);
  }
  .repo .item-row {
    background: transparent;
    border: none;
    border-radius: 0;
    min-height: 52px;
  }
  .grow-input {
    flex: 1;
  }
  .projects {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 0 16px 12px;
  }
  .gap {
    margin-top: 8px;
  }
</style>
