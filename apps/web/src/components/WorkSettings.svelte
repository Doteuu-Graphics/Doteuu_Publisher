<script lang="ts">
  // 프로젝트 설정의 "작업 저장소": 비공개 저장소를 고르거나 만들어 프로젝트 전체를 둔다
  import { call, type Dist } from '../lib/api';
  import { app } from '../lib/state.svelte';
  import { github } from '../lib/github.svelte';
  import { work } from '../lib/work.svelte';

  const d = $derived(app.dist!);
  const value = $derived(d.work ? `${d.work.owner}/${d.work.repo}` : '');
  const repos = $derived((github.repos ?? []).filter((r) => r.private && r.canPush));
  let name = $state('');

  async function use(owner: string, repo: string) {
    const id = d.id;
    const next = await app.run(() => call<Dist>('work.set', { distId: id, owner, repo }));
    if (!next) return;
    app.dist = next;
    await work.refresh(id);
    // 빈 저장소면 바로 첫 저장. 이미 이 프로젝트가 있으면 위의 알림에서 어느 쪽을 쓸지 고른다
    if (work.status?.standing === 'unsaved') await work.save(id);
  }

  async function create() {
    const repo = (name || `${d.id}-work`).trim();
    const r = await app.run(() => call<{ owner: string; name: string }>('work.create', { repo }));
    if (!r) return;
    await app.run(() => github.loadRepos());
    await use(r.owner, r.name);
  }

  async function unset() {
    if (!confirm('작업 저장소와 연결을 끊을까요?\n저장소에 저장한 것은 그대로 남지만, 더는 저장하거나 받지 않아요.')) return;
    const next = await app.run(() => call<Dist>('work.unset', { distId: d.id }));
    if (next) app.dist = next;
  }
</script>

<div class="section-title">
  <span class="grow">작업 저장소</span>
  <span class="status">{value || '이 PC에만 있음'}</span>
</div>
<div class="group">
  {#if github.connected && github.repos}
    <div class="item-row">
      <div class="text">
        <span class="title">비공개 저장소</span>
        <span class="desc">게시하지 않아도 프로젝트와 내 파일을 모두 저장해, 다른 PC에서 이어서 할 수 있어요</span>
      </div>
      <select
        class="wide"
        {value}
        disabled={app.busy || work.running}
        onchange={(e) => {
          const r = repos.find((x) => x.fullName === e.currentTarget.value);
          e.currentTarget.value = value;
          if (r) void use(r.owner, r.name);
        }}
      >
        <option value="" disabled>저장소 고르기</option>
        {#if value && !repos.some((r) => r.fullName === value)}<option {value}>{value}</option>{/if}
        {#each repos as r (r.fullName)}<option value={r.fullName}>{r.fullName}</option>{/each}
      </select>
    </div>
    <div class="item-row">
      <div class="text"><span class="title">새 비공개 저장소</span></div>
      <input class="mono" bind:value={name} placeholder={`${d.id}-work`} />
      <button onclick={create} disabled={app.busy || work.running}>만들어 쓰기</button>
    </div>
    {#if value}
      <div class="item-row">
        <div class="text">
          <span class="title">연결 끊기</span>
          <span class="desc">바뀐 것은 2분마다 확인해 저장해요. 끊으면 이 PC에만 남아요</span>
        </div>
        <button class="ghost danger" onclick={unset} disabled={app.busy || work.running}>끊기</button>
      </div>
    {/if}
  {:else if !github.connected}
    <div class="item-row">
      <div class="text"><span class="title">GitHub</span><span class="desc">연결하면 비공개 저장소를 고르거나 만들 수 있어요</span></div>
      <button class="primary" onclick={() => (app.view = 'account')}>연결하기</button>
    </div>
  {/if}
</div>

<style>
  .status {
    font-size: 12px;
    font-weight: 400;
  }
  .item-row select.wide {
    width: 320px;
  }
</style>
