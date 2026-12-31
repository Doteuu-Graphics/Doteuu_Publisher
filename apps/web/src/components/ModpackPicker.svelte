<script lang="ts">
  // 모드팩 고르기: 찾기 → 버전 → 서버용·플레이어용으로 나눈 결과 미리 보기 → 넣기.
  // 새 서버 화면과 모드·플러그인 탭이 함께 쓴다.
  import { untrack, type Snippet } from 'svelte';
  import { call, formatSize, openUrl, PACK_KINDS, type ModpackSummary, type PackSide } from '../lib/api';
  import { app } from '../lib/state.svelte';

  let {
    fixed = null,
    current = null,
    action,
    ready = true,
    onpick,
    onclose,
    children,
  }: {
    /** 이 모드팩의 버전만 고른다 (다른 버전으로 바꾸기) */
    fixed?: { id: string; title: string } | null;
    /** 지금 들어 있는 버전 */
    current?: string | null;
    /** 마지막 버튼 글 */
    action: string;
    ready?: boolean;
    onpick: (modrinthId: string, versionId: string) => Promise<void>;
    onclose: () => void;
    /** 마지막 버튼 위에 더 물을 것 (이름·주소) */
    children?: Snippet<[ModpackSummary]>;
  } = $props();

  interface Hit {
    project_id: string;
    title: string;
    description: string;
    author: string;
    icon_url?: string | null;
    downloads: number;
  }
  interface Version {
    id: string;
    version_number: string;
    version_type: string;
    loaders: string[];
    game_versions: string[];
    date_published: string;
  }

  let query = $state('');
  let hits = $state<Hit[]>([]);
  let loading = $state(false);
  let failed = $state('');
  let picked = $state<{ id: string; title: string } | null>(untrack(() => fixed));
  let versions = $state<Version[] | null>(null);
  let versionId = $state('');
  let summary = $state<ModpackSummary | null>(null);
  let step = $state('');
  let working = $state(false);

  let seq = 0;
  async function search() {
    const my = ++seq;
    loading = true;
    failed = '';
    try {
      const r = await call<{ hits: Hit[] }>('modrinth.browse', {
        query,
        projectType: 'modpack',
        categories: [],
        loaders: ['fabric', 'neoforge', 'forge'],
        versions: [],
        environment: null,
        openSource: false,
        index: query.trim() ? 'relevance' : 'downloads',
        offset: 0,
        limit: 20,
      });
      if (my === seq) hits = r.hits;
    } catch (e) {
      if (my === seq) failed = (e as Error).message;
    } finally {
      if (my === seq) loading = false;
    }
  }
  let typing: ReturnType<typeof setTimeout> | undefined;
  function typed() {
    clearTimeout(typing);
    typing = setTimeout(search, 350);
  }

  /** 오래 걸리는 일(모드팩 받기·나누기) 동안 지금 하는 일을 보여 준다 */
  async function busy<T>(f: () => Promise<T>): Promise<T | undefined> {
    working = true;
    failed = '';
    const timer = setInterval(async () => {
      try {
        step = (await call<{ text: string | null }>('publish.progress')).text ?? '';
      } catch {
        // 진행 글이 없어도 일은 계속된다
      }
    }, 500);
    try {
      return await f();
    } catch (e) {
      failed = (e as Error).message;
      return undefined;
    } finally {
      clearInterval(timer);
      working = false;
      step = '';
    }
  }

  async function pick(h: { id: string; title: string }) {
    picked = h;
    versions = null;
    summary = null;
    try {
      const all = await call<Version[]>('modrinth.versionList', { modrinthId: h.id, loaders: ['fabric', 'neoforge', 'forge'], gameVersions: [] });
      versions = all;
      versionId = (all.find((v) => v.version_type === 'release') ?? all[0])?.id ?? '';
      if (versionId) await inspect();
    } catch (e) {
      failed = (e as Error).message;
    }
  }

  async function inspect() {
    summary = null;
    const [id, version] = [picked!.id, versionId];
    const r = await busy(() => call<ModpackSummary>('modpack.inspect', { modrinthId: id, versionId: version }));
    if (r && r.versionId === versionId) summary = r;
  }

  async function finish() {
    await busy(() => onpick(picked!.id, versionId));
  }

  $effect(() => {
    untrack(() => (picked ? pick(picked) : search()));
  });

  const n = (v: number) => (v >= 1_000_000 ? `${(v / 1_000_000).toFixed(1)}M` : v >= 1000 ? `${Math.round(v / 1000)}K` : String(v));
</script>

{#snippet side(title: string, s: PackSide)}
  <div class="side">
    <div class="side-head"><span class="grow">{title}</span><span class="muted small">{formatSize(s.size)}</span></div>
    {#each s.kinds as k (k.kind)}
      <div class="kind-row"><span class="grow">{PACK_KINDS[k.kind] ?? k.kind}</span><span class="muted small">{k.files.toLocaleString()}개 · {formatSize(k.size)}</span></div>
    {:else}
      <div class="muted small">넣을 파일이 없어요.</div>
    {/each}
  </div>
{/snippet}

<div class="picker">
  <div class="row">
    {#if picked && !fixed}
      <button class="ghost" onclick={() => ((picked = null), (summary = null), hits.length || search())} disabled={working}>← 다른 모드팩</button>
    {:else}
      <button class="ghost" onclick={onclose} disabled={working}>← 돌아가기</button>
    {/if}
    {#if picked}
      <b class="grow">{picked.title}</b>
      <button class="ghost" onclick={() => openUrl(`https://modrinth.com/modpack/${picked!.id}`)}>Modrinth에서 보기</button>
    {:else}
      <input class="grow" bind:value={query} oninput={typed} placeholder="모드팩 이름으로 찾기 (예: COBBLEVERSE)" />
    {/if}
  </div>

  {#if failed}<div class="note danger">{failed}</div>{/if}

  {#if !picked}
    <div class="rows">
      {#each hits as h (h.project_id)}
        <button class="item-row hit" onclick={() => pick({ id: h.project_id, title: h.title })}>
          {#if h.icon_url}<img class="icon" src={h.icon_url} alt="" />{:else}<span class="icon"></span>{/if}
          <div class="text">
            <span class="title">{h.title} <span class="muted small">by {h.author}</span></span>
            <span class="desc">{h.description}</span>
          </div>
          <span class="muted small">⬇ {n(h.downloads)}</span>
        </button>
      {:else}
        <div class="empty">{loading ? '찾는 중…' : '찾은 모드팩이 없어요.'}</div>
      {/each}
    </div>
  {:else}
    <div class="group">
      <div class="item-row">
        <div class="text"><span class="title">버전</span></div>
        {#if versions}
          <select bind:value={versionId} onchange={inspect} disabled={working}>
            {#each versions as v (v.id)}
              <option value={v.id}
                >{v.version_number}{v.id === current ? ' (지금 버전)' : ''} · 게임 {v.game_versions.join(', ')}{v.version_type !== 'release' ? ` · ${v.version_type}` : ''} · {v.date_published.slice(0, 10)}</option
              >
            {/each}
          </select>
        {:else}<span class="muted small">불러오는 중…</span>{/if}
      </div>
      {#if summary}
        <div class="item-row">
          <div class="text"><span class="title">게임 · 모드 로더</span></div>
          <span>{summary.minecraft} · {summary.loader.type} {summary.loader.version}</span>
        </div>
      {/if}
    </div>
    {#if working}<div class="note">{step || '준비하는 중'}…</div>{/if}
    {#if summary}
      <div class="sides">
        {@render side('플레이어 (런처)', summary.client)}
        {@render side('서버 (서버 엔진)', summary.server)}
      </div>
      <p class="muted small lines">
        파일은 복사하거나 올리지 않아요. 런처와 서버 엔진이 모드팩을 만든 사람이 올린 원래 주소에서 직접 받아요. 어느 쪽에 넣을지는 나중에 파일마다 바꿀 수 있어요.
      </p>
      {#each summary.notes as t}<div class="muted small">{t}</div>{/each}
      {@render children?.(summary)}
      <div class="row end">
        <button class="primary big" onclick={finish} disabled={working || app.busy || !ready || versionId === current}>{versionId === current ? '지금 버전이에요' : action}</button>
      </div>
    {/if}
  {/if}
</div>

<style>
  .picker {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .hit {
    width: 100%;
    text-align: left;
    font: inherit;
    color: inherit;
  }
  .hit .desc {
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .icon {
    width: 40px;
    height: 40px;
    border-radius: 10px;
    flex: none;
    object-fit: cover;
    background: var(--field);
  }
  select {
    max-width: 420px;
  }
  .sides {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(240px, 1fr));
    gap: 12px;
  }
  .side {
    padding: 14px 16px;
    border-radius: var(--radius);
    background: var(--surface);
  }
  .side-head,
  .kind-row {
    display: flex;
    align-items: baseline;
    gap: 8px;
  }
  .side-head {
    font-weight: 600;
    margin-bottom: 8px;
  }
  .kind-row {
    padding: 3px 0;
    font-size: 13.5px;
  }
  .lines {
    margin: 0;
    line-height: 1.6;
  }
  .end {
    justify-content: flex-end;
  }
  .big {
    padding: 10px 28px;
  }
</style>
