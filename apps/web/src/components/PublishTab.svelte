<script lang="ts">
  import { onMount } from 'svelte';
  import { call, targetName, type Problem, type Published, type Uploaded } from '../lib/api';
  import { app } from '../lib/state.svelte';

  const p = $derived(app.current!);
  let problems = $state<Problem[]>([]);
  let publishDir = $state('');
  let checked = $state(false);
  let result = $state<Published | null>(null);
  let uploaded = $state<Uploaded | null>(null);

  async function check() {
    const r = await app.run(() => call<{ problems: Problem[]; publishDir: string }>('publish.check', { projectId: p.id }));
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
    const r = await app.run(() =>
      call<{ ok: boolean; problems?: Problem[]; published?: Published; uploaded?: Uploaded }>('publish.run', { projectId: p.id }),
    );
    if (!r) return;
    if (r.ok) {
      result = r.published!;
      uploaded = r.uploaded ?? null;
      problems = [];
    } else {
      problems = r.problems ?? [];
    }
  }
</script>

<section class="card">
  <h2>게시</h2>
  <p class="muted small">
    클라이언트 명세, 서버마다 서버 명세, <span class="mono">distribution.json</span>을 배포 폴더에 만들어요. Modrinth 파일은 복사하지 않고 원본
    주소와 해시만 적어요. 배포 폴더를 웹에 올리고 런처에 <span class="mono">distribution.json</span> 주소를 알려 주면 돼요.
  </p>
  <div class="row">
    <span class="muted small">배포 폴더</span>
    <code class="mono grow">{publishDir}</code>
  </div>
  <div class="row">
    <span class="muted small">채널 {p.channel.name} · 버전 {p.version}</span>
    <span class="grow"></span>
    <button onclick={check} disabled={app.busy}>검사</button>
    <button class="primary" onclick={publish} disabled={app.busy || problems.length > 0}>
      {app.busy ? '게시하는 중…' : p.storage ? '게시하고 GitHub에 올리기' : '게시'}
    </button>
  </div>
</section>

{#if checked && problems.length > 0}
  <section class="card">
    <h3>고칠 것 {problems.length}개</h3>
    {#each problems as pr}
      <div class="note danger">
        <strong>{targetName(p, pr.target)}</strong>{pr.item ? ` · ${pr.item}` : ''}: {pr.message}
      </div>
    {/each}
  </section>
{:else if checked && !result}
  <div class="note ok">문제없어요. 게시할 수 있어요.</div>
{/if}

{#if uploaded}
  <section class="card">
    <h3>GitHub에 올렸어요 · {uploaded.repository}</h3>
    <p class="small">새로 올린 파일 {uploaded.filesUploaded}개 · 이미 있던 파일 {uploaded.filesKept}개 · 커밋 <span class="mono">{uploaded.commit.slice(0, 7)}</span></p>
    <p class="muted small">런처에 알려 줄 주소 (실행 파일 옆 <span class="mono">launcher.json</span>):</p>
    <code class="mono">{JSON.stringify({ distribution: uploaded.distributionUrls[0] })}</code>
    {#if !uploaded.pages}
      <div class="note warn">
        GitHub Pages가 꺼져 있어요. 저장소 Settings → Pages에서 {p.storage?.branch ?? 'main'} 브랜치의 / (root)를 켜면 위 주소 대신 Pages 주소를 쓸 수 있어요.
      </div>
    {/if}
    {#if uploaded.distributionUrls.length > 1}
      <p class="muted small">다른 주소: {uploaded.distributionUrls.slice(1).join(' · ')}</p>
    {/if}
  </section>
{/if}

{#if result}
  <section class="card">
    <h3>게시했어요 ({result.updatedAt})</h3>
    <table>
      <tbody>
        {#each result.counts as [target, n]}
          <tr>
            <td>{targetName(p, target)}</td>
            <td>파일 {n}개</td>
            <td class="mono muted">
              {target === 'client' ? result.clientManifest : (result.serverManifests.find(([t]) => t === target)?.[1] ?? '')}
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
    <p class="muted small">새로 저장한 직접 만든 파일 {result.objectsWritten}개 · 폴더 {result.dir}</p>
  </section>
{/if}

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin-bottom: 12px;
  }
  p {
    margin: 0;
  }
  code {
    background: var(--surface-2);
    padding: 6px 10px;
    border-radius: var(--radius-xs);
    word-break: break-all;
  }
  td {
    padding: 4px 8px;
  }
  .mono {
    word-break: break-all;
  }
</style>
