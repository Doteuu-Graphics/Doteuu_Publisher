<script lang="ts">
  // 프로젝트 게시: 모든 서버의 명세 + 공지 + distribution.json 하나
  import { onMount } from 'svelte';
  import { addMods, type Message } from '../lib/addmods';
  import { call, saveText, type DistProblem, type DistPublished, type Uploaded } from '../lib/api';
  import type { MissingEssentials } from '../lib/essentials';
  import { app } from '../lib/state.svelte';
  import { when, work } from '../lib/work.svelte';

  const d = $derived(app.dist!);
  let problems = $state<DistProblem[]>([]);
  let publishDir = $state('');
  let checked = $state(false);
  let result = $state<DistPublished | null>(null);
  let uploaded = $state<Uploaded | null>(null);
  let copied = $state(false);
  let publishing = $state(false);

  // ---- 게시 전 미리 보기·게시 기록·예전 파일 ----
  interface Change {
    kind: 'added' | 'updated' | 'removed';
    side: string;
    name: string;
    from?: string;
    to?: string;
  }
  interface ServerDiff {
    id: string;
    name: string;
    status: 'new' | 'changed' | 'same' | 'removed' | 'unknown';
    changes: Change[];
  }
  interface History {
    at: string;
    summary: { added: number; updated: number; removed: number };
    servers: ServerDiff[];
  }
  let preview = $state<ServerDiff[] | null>(null);
  let compat = $state<{ server: string; serverName: string; errors: number }[]>([]);
  let changes = $state<ServerDiff[] | null>(null);
  let history = $state<History[]>([]);
  let openHistory = $state<number | null>(null);
  let cleanupInfo = $state<{ count: number; bytes: number } | null>(null);
  let confirmCompat = $state(false);
  /** 서버마다 빠진 내 필수 모드 */
  let essentials = $state<MissingEssentials[]>([]);
  let askEssentials = $state(false);
  let essentialStep = $state('');
  let essentialMessages = $state<Message[]>([]);

  async function addEssentials(s: MissingEssentials) {
    essentialMessages = [];
    const r = await addMods(s.server, s.missing, (t) => (essentialStep = t));
    essentialMessages = r.messages;
    await app.loadList();
    await loadPreview();
  }
  async function withoutEssentials(s: MissingEssentials) {
    await app.run(() => call('essentials.without', { projectId: s.server, ids: s.missing.map((e) => e.id), without: true }));
    await loadPreview();
  }

  async function loadPreview() {
    try {
      const r = await call<{ changes: ServerDiff[]; compat: typeof compat; essentials: MissingEssentials[] }>('publish.preview', { distId: d.id });
      preview = r.changes;
      compat = r.compat;
      essentials = r.essentials;
      if (!essentials.length) askEssentials = false;
    } catch {
      preview = null;
    }
  }
  async function loadHistory() {
    try {
      history = await call<History[]>('publish.history', { distId: d.id });
    } catch {
      history = [];
    }
  }
  async function loadCleanup() {
    try {
      cleanupInfo = await call<{ count: number; bytes: number }>('publish.cleanup', { distId: d.id, apply: false });
    } catch {
      cleanupInfo = null;
    }
  }
  async function cleanup() {
    const r = await app.run(() => call<{ count: number; bytes: number }>('publish.cleanup', { distId: d.id, apply: true }));
    if (r) cleanupInfo = { count: 0, bytes: 0 };
  }

  async function check() {
    const r = await app.run(() => call<{ problems: DistProblem[]; publishDir: string }>('publish.check', { distId: d.id }));
    if (r) {
      problems = r.problems;
      publishDir = r.publishDir;
      checked = true;
    }
    loadPreview();
  }
  onMount(() => {
    check();
    loadHistory();
    loadCleanup();
  });

  const pending = $derived((preview ?? []).filter((s) => s.status !== 'same'));
  const kindLabel = { added: '추가', updated: '버전 변경', removed: '제거' } as const;
  const statusLabel = { new: '처음 게시', changed: '바뀜', same: '그대로', removed: '목록에서 빠짐', unknown: '비교할 이전 게시가 없음' } as const;
  const size = (n: number) => (n >= 1 << 20 ? `${(n / (1 << 20)).toFixed(1)}MB` : `${Math.ceil(n / 1024)}KB`);

  /** 게시하는 동안만 진행 상황을 읽는다 */
  let progressText = $state<string | null>(null);

  /** 다른 PC에서 저장하거나 게시한, 이 PC가 아직 받지 않은 것 */
  let stale = $state<{ kind: 'work' | 'published'; at: string | null } | null>(null);
  /** 비공개로 바꿨지만 공개 저장소에 아직 남아 있는 파일 */
  let exposed = $state(0);
  let workError = $state('');

  async function purge() {
    if (!confirm(`공개 저장소에 남아 있는 비공개 파일 ${exposed}개를 지울까요?\n되돌릴 수 없어요. 아직 새 배포를 적용하지 않은 서버는 예전 주소로 이 파일을 받을 수 없어요.`)) return;
    const r = await app.run(() => call<{ deleted: number }>('publish.purgePrivate', { distId: d.id }));
    if (r) exposed = 0;
  }

  async function publish(force = false, withoutEssentials = false) {
    if (force && !confirm('이 PC의 내용으로 게시할까요?\n다른 PC에서 바꾼 것은 배포와 작업 저장소에서 사라져요.')) return;
    stale = null;
    workError = '';
    result = null;
    uploaded = null;
    publishing = true;
    progressText = null;
    const timer = setInterval(async () => {
      try {
        progressText = (await call<{ text: string | null }>('publish.progress', {})).text;
      } catch {
        /* 진행 상황은 보조 정보라 못 읽어도 게시는 계속된다 */
      }
    }, 700);
    const r = await app.run(() =>
      call<{ ok: boolean; problems?: DistProblem[]; published?: DistPublished; uploaded?: Uploaded; changes?: ServerDiff[]; stale?: NonNullable<typeof stale>; exposed?: number; work?: { error?: string }; essentials?: MissingEssentials[] }>(
        'publish.run',
        { distId: d.id, force, withoutEssentials },
      ),
    );
    clearInterval(timer);
    progressText = null;
    publishing = false;
    if (!r) return;
    askEssentials = !!r.essentials?.length;
    if (r.ok) {
      result = r.published!;
      uploaded = r.uploaded ?? null;
      changes = r.changes ?? null;
      exposed = r.exposed ?? 0;
      workError = r.work?.error ?? '';
      if (d.work) void work.refresh(d.id);
      problems = [];
      preview = null;
      confirmCompat = false;
      loadHistory();
      loadCleanup();
    } else {
      problems = r.problems ?? [];
      essentials = r.essentials ?? essentials;
      stale = r.stale ?? null;
      if (stale?.kind === 'work') void work.refresh(d.id);
    }
  }

  /** 런처 exe 옆에 두면 플레이어가 주소를 넣지 않아도 되는 파일 */
  async function downloadLauncherConfig(url: string) {
    await saveText('launcher.json', `${JSON.stringify({ distribution: url }, null, 2)}\n`);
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
    <span class="desc" title={publishDir}>
      {#if publishing}{progressText ?? '게시 준비 중'}…{:else}서버 {d.servers.length}{status ? ` · ${status}` : ''}{/if}
    </span>
  </div>
  <button onclick={check} disabled={app.busy}>검사</button>
  <button
    class="primary big"
    onclick={() => publish()}
    disabled={app.busy || problems.length > 0 || d.servers.length === 0 || (compat.length > 0 && !confirmCompat)}
  >
    {publishing ? '게시하는 중…' : '게시'}
  </button>
</div>

{#if stale}
  <div class="note warn gap row">
    <span class="grow">
      {#if stale.kind === 'work'}
        다른 PC에서 저장한 더 새 작업이 있어서 게시하지 않았어요. 위에서 먼저 받은 뒤 게시하세요.
      {:else}
        다른 PC에서 {stale.at ? `${when(stale.at)}에 ` : ''}게시한 더 새 배포가 있어서 게시하지 않았어요. 이대로 게시하면 그때 바꾼 서버·모드가 예전 것으로 돌아가요. 그 PC에서 작업 저장소에 저장한 뒤 여기서 받으세요.
      {/if}
    </span>
    <button class="ghost danger" onclick={() => publish(true, true)} disabled={app.busy}>그래도 게시</button>
  </div>
{/if}
{#if exposed > 0}
  <div class="note warn gap row">
    <span class="grow">비공개로 둔 파일 {exposed}개가 예전에 게시할 때 공개 저장소에 올라가 아직 남아 있어요. 서버에 새 배포를 적용한 뒤 지우세요.</span>
    <button class="danger" onclick={purge} disabled={app.busy}>공개 저장소에서 지우기</button>
  </div>
{/if}
{#if workError}<div class="note warn gap">게시는 됐지만 작업 저장소에는 저장하지 못했어요. {workError}</div>{/if}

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

{#snippet diffList(list: ServerDiff[])}
  <div class="group">
    {#each list as s (s.id)}
      <div class="item-row slim diff">
        <div class="text">
          <span class="title">{s.name} <span class="muted small">{statusLabel[s.status]}</span></span>
          {#each s.changes as c}
            <span class="desc change">
              <span class="chip" class:accent={c.kind === 'added'} class:warn={c.kind === 'removed'}>{c.kind === 'updated' && !c.from && !c.to ? '내용 변경' : kindLabel[c.kind]}</span>
              {c.name}
              {#if c.kind === 'updated' && (c.from || c.to)}<span class="mono">{c.from ?? '?'} → {c.to ?? '?'}</span>{:else if c.to || c.from}<span class="mono">{c.to ?? c.from}</span>{/if}
              <span class="muted">· {c.side}</span>
            </span>
          {/each}
        </div>
      </div>
    {/each}
  </div>
{/snippet}

{#if essentials.length > 0 && !result}
  <div class="section-title">{askEssentials ? '게시하기 전에 확인해 주세요' : '빠진 필수 모드'}</div>
  <div class="rows">
    {#each essentials as s (s.server)}
      <div class="item-row lack">
        <div class="text">
          <span class="title">{s.serverName} <span class="muted small">{s.missing.length}개</span></span>
          <span class="desc wrap">{s.missing.map((e) => e.title).join(', ')}</span>
        </div>
        <button class="primary" onclick={() => addEssentials(s)} disabled={app.busy || !!essentialStep}>넣기</button>
        <button class="ghost" onclick={() => withoutEssentials(s)} disabled={app.busy || !!essentialStep} title="다음부터 이 서버에서는 묻지 않아요">이 서버는 제외</button>
      </div>
    {/each}
  </div>
  {#if essentialStep}<p class="muted small foot">{essentialStep}…</p>{/if}
  {#if askEssentials}
    <div class="note warn gap row">
      <span class="grow">내 필수 모드가 빠진 서버가 있어서 아직 게시하지 않았어요. 넣고 다시 게시할까요, 이대로 게시할까요?</span>
      <button onclick={() => publish(false, true)} disabled={app.busy || !!essentialStep}>이대로 게시</button>
    </div>
  {/if}
{/if}
{#each essentialMessages as m}<div class="note {m.tone} gap">{m.text}</div>{/each}

{#if compat.length > 0 && !result}
  <div class="note warn gap row">
    <span class="grow">
      호환성 검사에 문제가 있어요: {compat.map((c) => `${c.serverName} ${c.errors}개`).join(', ')}. 서버 화면의 "검사"에서 고칠 수 있어요.
    </span>
    <label class="check"><input type="checkbox" bind:checked={confirmCompat} /> 그래도 게시</label>
  </div>
{/if}

{#if preview && !result}
  <div class="section-title">게시하면 바뀌는 것</div>
  {#if pending.length === 0}
    <div class="empty">지난 게시와 같아요.</div>
  {:else}
    {@render diffList(pending)}
  {/if}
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
    <button onclick={() => downloadLauncherConfig(uploaded!.distributionUrls[0])}>launcher.json</button>
  </div>
  <div class="note gap">
    플레이어는 공식 도트 런처의 <b>설정 › 서버 목록 주소</b>에 이 주소를 넣으면 돼요. 런처를 직접 나눠 줄 때는
    <span class="mono">launcher.json</span>을 받아 런처 실행 파일 옆에 두면 주소를 넣지 않아도 바로 서버 목록이 열려요.
  </div>
  {#if !uploaded.pages}
    <div class="note warn gap">
      GitHub Pages가 꺼져 있어요. 저장소 Settings → Pages에서 {d.storage?.branch ?? 'main'} / (root)를 켜세요.
    </div>
  {/if}
{/if}

{#if changes && changes.some((s) => s.status !== 'same')}
  <div class="section-title">이번 게시에서 바뀐 것</div>
  {@render diffList(changes.filter((s) => s.status !== 'same'))}
{/if}

{#if result}
  <div class="section-title">게시한 서버 <span class="muted">{when(result.updatedAt)}</span></div>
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

{#if cleanupInfo && cleanupInfo.count > 0}
  <div class="section-title">예전 파일</div>
  <div class="item-row">
    <div class="text">
      <span class="title">지금은 쓰지 않는 파일 {cleanupInfo.count}개 · {size(cleanupInfo.bytes)}</span>
      <span class="desc">현재 게시와 직전 2번 게시가 쓰는 파일은 남겨요. 지우면 그보다 오래된 게시로는 되돌릴 수 없어요.</span>
    </div>
    <button onclick={cleanup} disabled={app.busy}>정리하기</button>
  </div>
{/if}

{#if history.length}
  <div class="section-title">게시 기록</div>
  <div class="group">
    {#each history as h, i (h.at)}
      <div class="item-row slim hist" role="button" tabindex="0" onclick={() => (openHistory = openHistory === i ? null : i)} onkeydown={(e) => e.key === 'Enter' && (openHistory = openHistory === i ? null : i)}>
        <div class="text">
          <span class="title">{when(h.at)}</span>
          <span class="desc">
            {[h.summary.updated && `버전 변경 ${h.summary.updated}`, h.summary.added && `추가 ${h.summary.added}`, h.summary.removed && `제거 ${h.summary.removed}`].filter(Boolean).join(' · ') || (h.servers.some((s) => s.status === 'new') ? '처음 게시' : '바뀐 파일 없음')}
          </span>
        </div>
      </div>
      {#if openHistory === i}{@render diffList(h.servers.filter((s) => s.status !== 'same'))}{/if}
    {/each}
  </div>
{/if}

<style>
  .diff .text {
    gap: 4px;
  }
  .change {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }
  .hist {
    cursor: pointer;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 6px;
    white-space: nowrap;
  }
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
  .wrap {
    white-space: normal;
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
