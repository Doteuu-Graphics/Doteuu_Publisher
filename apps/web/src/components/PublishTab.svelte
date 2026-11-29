<script lang="ts">
  // 프로젝트 게시: 모든 서버의 명세 + 공지 + distribution.json 하나
  import { onMount } from 'svelte';
  import { call, type DistProblem, type DistPublished, type Uploaded } from '../lib/api';
  import { app } from '../lib/state.svelte';

  const d = $derived(app.dist!);
  let problems = $state<DistProblem[]>([]);
  let publishDir = $state('');
  let checked = $state(false);
  let result = $state<DistPublished | null>(null);
  let uploaded = $state<Uploaded | null>(null);
  let copied = $state(false);
  let publishing = $state(false);

  async function check() {
    const r = await app.run(() => call<{ problems: DistProblem[]; publishDir: string }>('publish.check', { distId: d.id }));
    if (r) {
      problems = r.problems;
      publishDir = r.publishDir;
      checked = true;
    }
  }
  onMount(check);

  async function publish() {
    result = null;
    uploaded = null;
    publishing = true;
    const r = await app.run(() =>
      call<{ ok: boolean; problems?: DistProblem[]; published?: DistPublished; uploaded?: Uploaded }>('publish.run', { distId: d.id }),
    );
    publishing = false;
    if (!r) return;
    if (r.ok) {
      result = r.published!;
      uploaded = r.uploaded ?? null;
      problems = [];
    } else {
      problems = r.problems ?? [];
    }
  }

  async function copy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
      copied = true;
      setTimeout(() => (copied = false), 1500);
    } catch {
      /* 복사를 못 하면 주소를 직접 고르면 된다 */
    }
  }

  const status = $derived(
    !checked ? '' : problems.length > 0 ? `고칠 것 ${problems.length}개` : result ? '게시했어요' : '게시할 수 있어요',
  );
  const files = (s: DistPublished['servers'][number]) => s.counts.reduce((n, [, c]) => n + c, 0);
</script>

<div class="hero glass">
  <div class="text">
    <span class="title">{d.storage ? `${d.storage.owner}/${d.storage.repo}` : '이 PC의 배포 폴더'}</span>
    <span class="desc" title={publishDir}>서버 {d.servers.length}{status ? ` · ${status}` : ''}</span>
  </div>
  <button onclick={check} disabled={app.busy}>검사</button>
  <button class="primary big" onclick={publish} disabled={app.busy || problems.length > 0 || d.servers.length === 0}>
    {publishing ? '게시하는 중…' : '게시'}
  </button>
</div>

{#if checked && problems.length > 0}
  <div class="section-title">고칠 것</div>
  <div class="rows">
    {#each problems as pr}
      <div class="note danger">
        <strong>{pr.serverName}</strong> · {pr.target === 'client' ? '클라이언트' : pr.target}{pr.item ? ` · ${pr.item}` : ''} — {pr.message}
      </div>
    {/each}
  </div>
{/if}

{#if uploaded}
  <div class="section-title">런처에 넣을 주소</div>
  <div class="item-row">
    <div class="text">
      <span class="title mono url">{uploaded.distributionUrls[0]}</span>
      <span class="desc">
        새 파일 {uploaded.filesUploaded} · 그대로 {uploaded.filesKept} · 커밋 <span class="mono">{uploaded.commit.slice(0, 7)}</span>
      </span>
    </div>
    <button class="primary" onclick={() => copy(uploaded!.distributionUrls[0])}>{copied ? '복사했어요' : '복사'}</button>
  </div>
  {#if !uploaded.pages}
    <div class="note warn gap">
      GitHub Pages가 꺼져 있어요. 저장소 Settings → Pages에서 {d.storage?.branch ?? 'main'} / (root)를 켜세요.
    </div>
  {/if}
{/if}

{#if result}
  <div class="section-title">게시한 서버 <span class="muted">{result.updatedAt}</span></div>
  <div class="group">
    {#each result.servers as s (s.id)}
      <div class="item-row slim" title={s.clientManifest}>
        <div class="text"><span class="title">{s.name}</span></div>
        <span class="muted">파일 {files(s)}개</span>
      </div>
    {/each}
  </div>
  {#if result.notices.length}<p class="muted small foot">공지 파일 {result.notices.length}개도 함께 올렸어요.</p>{/if}
{/if}

<style>
  .hero {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 18px 20px;
    border-radius: var(--radius);
  }
  .hero .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .hero .title {
    font-size: 17px;
    font-weight: 700;
  }
  .hero .desc {
    font-size: 13px;
    color: var(--muted);
  }
  .big {
    padding: 10px 26px;
  }
  .url {
    font-size: 13px;
    white-space: normal;
    word-break: break-all;
  }
  .gap {
    margin-top: 8px;
  }
  .slim {
    min-height: 46px;
    padding-top: 8px;
    padding-bottom: 8px;
  }
  .foot {
    margin: 8px 2px 0;
  }
</style>
