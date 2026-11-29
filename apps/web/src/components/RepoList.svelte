<script lang="ts">
  // 배포 저장소: 내 저장소 목록, 새로 만들기, 저장소에 보관된 프로젝트 가져오기(다시 설치한 경우)
  import { onMount } from 'svelte';
  import { call, type Project } from '../lib/api';
  import { github, type RemoteProject, type RepoSummary } from '../lib/github.svelte';
  import { app } from '../lib/state.svelte';

  let newName = $state('dot-dist');
  let created = $state<string | null>(null);
  let open = $state<string | null>(null);
  let remote = $state<{ branch: string; projects: RemoteProject[] } | null>(null);

  onMount(() => app.run(() => github.loadRepos()));

  async function create() {
    created = null;
    const r = await app.run(() => github.create(newName.trim()));
    if (r) created = `${r.owner}/${r.name}를 만들었어요.${r.pages ? ` Pages: ${r.pages}` : ' Pages는 첫 게시 때 켜요.'}`;
  }

  async function look(r: RepoSummary) {
    if (open === r.fullName) {
      open = null;
      return;
    }
    open = r.fullName;
    remote = null;
    remote = (await app.run(() => call<{ branch: string; projects: RemoteProject[] }>('github.remoteProjects', { owner: r.owner, repo: r.name }))) ?? null;
  }

  async function bring(r: RepoSummary, id: string) {
    const p = await app.run(() =>
      call<Project>('github.importProject', { owner: r.owner, repo: r.name, branch: remote?.branch ?? r.defaultBranch, id }),
    );
    if (p) {
      await app.loadList();
      await app.open(p.id);
    }
  }
</script>

<section class="card">
  <h3>배포 저장소</h3>
  <p class="muted small">
    게시할 공개 저장소예요. 도트 퍼블리셔가 만든 저장소에는 게시할 때마다 프로젝트도 함께 보관돼서, 퍼블리셔를 다시 설치하거나 다른 PC에서도 여기서 가져올 수 있어요.
  </p>
  <div class="row">
    <input class="mono grow" bind:value={newName} placeholder="저장소 이름 (예: dot-dist)" />
    <button class="primary" onclick={create} disabled={app.busy || !newName.trim()}>새 저장소 만들기</button>
  </div>
  {#if created}<div class="note ok">{created}</div>{/if}

  {#if github.repos === null}
    <p class="muted small">저장소 목록을 불러오는 중…</p>
  {:else if github.repos.length === 0}
    <p class="muted small">쓸 수 있는 저장소가 없어요. 새로 만들거나, 토큰에 저장소 권한을 주세요.</p>
  {:else}
    <div class="list">
      {#each github.repos as r (r.fullName)}
        <div class="repo">
          <div class="row">
            <span class="mono grow">{r.fullName}</span>
            {#if r.dot}<span class="chip accent">도트 퍼블리셔</span>{/if}
            {#if r.private}<span class="chip warn">비공개</span>{/if}
            {#if r.hasPages}<span class="chip">Pages</span>{/if}
            <button class="ghost" onclick={() => look(r)}>{open === r.fullName ? '닫기' : '프로젝트 보기'}</button>
          </div>
          {#if open === r.fullName}
            <div class="projects">
              {#if !remote}
                <span class="muted small">살펴보는 중…</span>
              {:else if remote.projects.length === 0}
                <span class="muted small">보관된 프로젝트가 없어요. 이 저장소에 처음 게시하면 생겨요.</span>
              {:else}
                {#each remote.projects as p (p.id)}
                  <div class="row">
                    <span class="grow">{p.name} <span class="muted small">· {p.id} · {p.minecraft}</span></span>
                    {#if p.here}
                      <span class="chip">이 PC에 있음</span>
                    {:else}
                      <button onclick={() => bring(r, p.id)} disabled={app.busy}>가져오기</button>
                    {/if}
                  </div>
                {/each}
              {/if}
            </div>
          {/if}
        </div>
      {/each}
    </div>
  {/if}
</section>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  p {
    margin: 0;
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .repo {
    padding: 8px 10px;
    border-radius: var(--radius-sm);
    background: var(--glass);
  }
  .projects {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-top: 8px;
    padding-top: 8px;
    border-top: 1px solid var(--separator);
  }
</style>
