<script lang="ts">
  // Modrinth 찾기: 웹사이트와 같은 필터·정렬·페이지, 프로젝트 상세(소개·갤러리·버전·변경 내역)와 넣기.
  import { untrack } from 'svelte';
  import { call, openUrl, type Project } from '../lib/api';
  import { app } from '../lib/state.svelte';
  import { linkClicks, markdown, svgIcon } from '../lib/markdown';

  let { onclose }: { onclose: () => void } = $props();
  const p = $derived(app.current!);

  type Kind = 'mod' | 'plugin' | 'resourcepack' | 'shader';
  const KINDS: { id: Kind; label: string }[] = [
    { id: 'mod', label: '모드' },
    { id: 'plugin', label: '플러그인' },
    { id: 'resourcepack', label: '리소스팩' },
    { id: 'shader', label: '쉐이더' },
  ];
  const SORTS = [
    { id: 'relevance', label: '관련도' },
    { id: 'downloads', label: '다운로드' },
    { id: 'follows', label: '팔로우' },
    { id: 'newest', label: '최신' },
    { id: 'updated', label: '최근 업데이트' },
  ];
  const PAGE_SIZES = [20, 50, 100];

  interface Hit {
    project_id: string;
    slug: string;
    title: string;
    description: string;
    author: string;
    icon_url?: string | null;
    downloads: number;
    follows: number;
    date_modified: string;
    display_categories?: string[];
    categories?: string[];
    project_type: string;
    client_side?: string;
    server_side?: string;
  }
  interface Tag {
    name: string;
    icon: string;
    project_type?: string;
    header?: string;
    supported_project_types?: string[];
  }

  // ---- 이 서버에 맞는 기본 필터 ----
  function defaultLoaders(k: Kind): string[] {
    if (k === 'mod') {
      // 플레이어의 로더와 모드 서버의 로더
      const out = new Set<string>(p.loader ? [p.loader.type] : []);
      for (const t of p.targets) if (['fabric', 'neoforge', 'forge'].includes(t.software.name)) out.add(t.software.name);
      return [...out];
    }
    if (k === 'plugin') {
      const out = new Set<string>();
      for (const t of p.targets) {
        if (['paper', 'purpur'].includes(t.software.name)) ['paper', 'purpur', 'spigot', 'bukkit'].forEach((l) => out.add(l));
        if (t.software.name === 'velocity') out.add('velocity');
      }
      return [...out];
    }
    return [];
  }

  let kind = $state<Kind>('mod');
  let query = $state('');
  let sort = $state('relevance');
  let pageSize = $state(20);
  let page = $state(0);
  let categories = $state<string[]>([]);
  let loaders = $state<string[]>(defaultLoaders('mod'));
  let environment = $state<'' | 'client' | 'server'>('');
  let openSource = $state(false);
  let thisVersion = $state(true);

  let hits = $state<Hit[]>([]);
  let total = $state(0);
  let loading = $state(false);
  let failed = $state('');

  let categoryTags = $state<Tag[]>([]);
  let loaderTags = $state<Tag[]>([]);

  async function loadTags() {
    try {
      categoryTags = await call<Tag[]>('modrinth.tags', { kind: 'category' });
      loaderTags = await call<Tag[]>('modrinth.tags', { kind: 'loader' });
    } catch {
      // 필터 목록 없이도 검색은 된다
    }
  }
  loadTags();

  const kindCategories = $derived(categoryTags.filter((t) => t.project_type === kind));
  const headers = $derived([...new Set(kindCategories.map((t) => t.header ?? ''))]);
  const kindLoaders = $derived(
    loaderTags.filter((t) => (t.supported_project_types ?? []).includes(kind) && !['minecraft', 'datapack'].includes(t.name)),
  );

  let seq = 0;
  async function search() {
    const my = ++seq;
    loading = true;
    failed = '';
    try {
      const r = await call<{ hits: Hit[]; total_hits: number }>('modrinth.browse', {
        query,
        projectType: kind,
        categories,
        loaders,
        versions: thisVersion ? [p.minecraft] : [],
        environment: environment || null,
        openSource,
        index: sort,
        offset: page * pageSize,
        limit: pageSize,
      });
      if (my !== seq) return;
      hits = r.hits;
      total = r.total_hits;
    } catch (e) {
      if (my === seq) failed = (e as Error).message;
    } finally {
      if (my === seq) loading = false;
    }
  }

  // 조건이 바뀌면 다시 찾기 (입력은 잠깐 기다렸다가)
  let typing: ReturnType<typeof setTimeout> | undefined;
  $effect(() => {
    void [kind, sort, pageSize, page, categories.length, loaders.length, environment, openSource, thisVersion];
    clearTimeout(typing);
    typing = setTimeout(search, 0);
  });
  function typed() {
    clearTimeout(typing);
    page = 0;
    typing = setTimeout(search, 350);
  }

  function setKind(k: Kind) {
    kind = k;
    categories = [];
    loaders = defaultLoaders(k);
    page = 0;
    detail = null;
  }
  function toggle(list: string[], v: string): string[] {
    page = 0;
    return list.includes(v) ? list.filter((x) => x !== v) : [...list, v];
  }

  const pages = $derived(Math.max(1, Math.ceil(total / pageSize)));
  const inProject = (id: string) => p.items.some((i) => i.source.provider === 'modrinth' && i.source.projectId === id);
  const n = (v: number) =>
    v >= 1_000_000 ? `${(v / 1_000_000).toFixed(1)}M` : v >= 1000 ? `${(v / 1000).toFixed(v >= 10_000 ? 0 : 1)}K` : String(v);
  function ago(iso: string): string {
    const d = (Date.now() - new Date(iso).getTime()) / 86_400_000;
    if (d < 1) return '오늘';
    if (d < 30) return `${Math.floor(d)}일 전`;
    if (d < 365) return `${Math.floor(d / 30)}개월 전`;
    return `${Math.floor(d / 365)}년 전`;
  }

  // ---- 넣기 ----
  interface AddAnswer {
    needsConfirm?: boolean;
    project?: Project;
    added?: { name: string; notes: string[]; dependency: boolean }[];
    skipped?: { name: string; reason: string }[];
    optional?: { id: string; title: string; iconUrl?: string }[];
    conflicts?: { name: string; with: string }[];
  }
  let messages = $state<{ tone: 'ok' | 'warn'; text: string }[]>([]);
  let suggestions = $state<{ id: string; title: string; iconUrl?: string }[]>([]);
  let pending = $state<{ id: string; versionId?: string; conflicts: { name: string; with: string }[] } | null>(null);

  async function add(id: string, versionId?: string, confirm = false) {
    messages = [];
    const r = await app.run(() =>
      call<AddAnswer>('items.addModrinth', { projectId: p.id, modrinthId: id, versionId, confirm }),
    );
    if (!r) return;
    if (r.needsConfirm) {
      pending = { id, versionId, conflicts: r.conflicts ?? [] };
      return;
    }
    pending = null;
    if (r.project) app.replace(r.project);
    const names = (r.added ?? []).map((a) => a.name + (a.dependency ? '(필요해서 함께)' : ''));
    if (names.length) messages.push({ tone: 'ok', text: `${names.join(', ')}을(를) 넣었어요.` });
    for (const s of r.skipped ?? []) messages.push({ tone: 'warn', text: `${s.name}: ${s.reason}` });
    for (const c of r.conflicts ?? []) messages.push({ tone: 'warn', text: `${c.name}은(는) ${c.with}와(과) 함께 쓸 수 없다고 해요.` });
    suggestions = (r.optional ?? []).filter((o) => !inProject(o.id));
  }

  // ---- 상세 ----
  interface Page {
    id: string;
    slug: string;
    title: string;
    description: string;
    body: string;
    icon_url?: string;
    downloads: number;
    followers: number;
    categories: string[];
    gallery: { url: string; title?: string; featured?: boolean }[];
    source_url?: string;
    project_type: string;
    license?: { id: string; name: string };
  }
  interface VersionRow {
    id: string;
    name: string;
    version_number: string;
    version_type: string;
    loaders: string[];
    game_versions: string[];
    date_published: string;
    changelog?: string;
    downloads: number;
    dependencies: { project_id?: string; dependency_type: string }[];
  }
  let detail = $state<{ hit: Hit; page?: Page; versions?: VersionRow[] } | null>(null);
  let tab = $state<'about' | 'gallery' | 'versions'>('about');
  let onlyFit = $state(true);
  let openLog = $state<string | null>(null);

  async function openDetail(hit: Hit) {
    detail = { hit };
    tab = 'about';
    openLog = null;
    try {
      const page = await call<Page>('modrinth.page', { modrinthId: hit.project_id });
      if (detail?.hit.project_id === hit.project_id) detail = { ...detail, page };
      await loadVersions();
    } catch (e) {
      failed = (e as Error).message;
    }
  }
  async function loadVersions() {
    if (!detail) return;
    const id = detail.hit.project_id;
    const fitLoaders = kind === 'resourcepack' || kind === 'shader' ? [] : loaders;
    const versions = await call<VersionRow[]>('modrinth.versionList', {
      modrinthId: id,
      loaders: onlyFit ? fitLoaders : [],
      gameVersions: onlyFit ? [p.minecraft] : [],
    });
    if (detail?.hit.project_id === id) detail = { ...detail, versions };
  }
  $effect(() => {
    void onlyFit;
    untrack(() => {
      if (detail?.page) loadVersions();
    });
  });
</script>

<div class="browser">
  <div class="top glass">
    <button class="ghost" onclick={onclose} title="들어 있는 것으로 돌아가기">← 들어 있는 것</button>
    <div class="kinds">
      {#each KINDS as k}
        <button class="kind" class:active={kind === k.id} onclick={() => setKind(k.id)}>{k.label}</button>
      {/each}
    </div>
    <input class="grow" bind:value={query} oninput={typed} placeholder="Modrinth에서 찾기" />
    <select bind:value={sort} title="정렬">
      {#each SORTS as s}<option value={s.id}>{s.label}</option>{/each}
    </select>
    <select bind:value={pageSize} onchange={() => (page = 0)} title="한 페이지에">
      {#each PAGE_SIZES as s}<option value={s}>{s}개</option>{/each}
    </select>
  </div>

  {#each messages as m}<div class="note {m.tone}">{m.text}</div>{/each}
  {#if pending}
    <div class="note warn confirm">
      <span class="grow">
        {#each pending.conflicts as c}{c.name}은(는) {c.with}와(과) 함께 쓸 수 없다고 해요. {/each}그래도 넣을까요?
      </span>
      <button onclick={() => (pending = null)}>그만두기</button>
      <button class="primary" onclick={() => add(pending!.id, pending!.versionId, true)}>그래도 넣기</button>
    </div>
  {/if}
  {#if suggestions.length}
    <div class="note suggest">
      <span class="grow">함께 쓰면 좋은 것(선택):</span>
      {#each suggestions as s (s.id)}
        <button class="ghost" onclick={() => add(s.id)}>+ {s.title}</button>
      {/each}
      <button class="icon-btn" title="닫기" onclick={() => (suggestions = [])}>✕</button>
    </div>
  {/if}

  <div class="body" class:with-detail={detail !== null}>
    <aside class="filters" class:hidden={detail !== null}>
      <label class="check"><input type="checkbox" bind:checked={thisVersion} onchange={() => (page = 0)} /> 게임 {p.minecraft}만</label>
      <label class="check"><input type="checkbox" bind:checked={openSource} onchange={() => (page = 0)} /> 오픈 소스만</label>
      {#if kind === 'mod'}
        <div class="f-title">환경</div>
        {#each [['', '전체'], ['client', '클라이언트'], ['server', '서버']] as [v, label]}
          <label class="check"><input type="radio" name="env" value={v} bind:group={environment} onchange={() => (page = 0)} /> {label}</label>
        {/each}
      {/if}
      {#if kindLoaders.length}
        <div class="f-title">로더</div>
        {#each kindLoaders as t (t.name)}
          <button class="tag" class:on={loaders.includes(t.name)} onclick={() => (loaders = toggle(loaders, t.name))}>
            <span class="ti">{@html svgIcon(t.icon)}</span>{t.name}
          </button>
        {/each}
      {/if}
      {#each headers as h}
        <div class="f-title">{h === 'categories' ? '카테고리' : h === 'features' ? '기능' : h === 'resolutions' ? '해상도' : h === 'performance impact' ? '성능 부담' : h}</div>
        {#each kindCategories.filter((t) => (t.header ?? '') === h) as t (t.name)}
          <button class="tag" class:on={categories.includes(t.name)} onclick={() => (categories = toggle(categories, t.name))}>
            <span class="ti">{@html svgIcon(t.icon)}</span>{t.name}
          </button>
        {/each}
      {/each}
    </aside>

    <section class="results">
      <div class="meta muted small">
        {#if loading}찾는 중…{:else if failed}<span class="danger">{failed}</span>{:else}{total.toLocaleString()}개{/if}
      </div>
      {#each hits as h (h.project_id)}
        <div class="card" class:sel={detail?.hit.project_id === h.project_id} role="button" tabindex="0" onclick={() => openDetail(h)} onkeydown={(e) => e.key === 'Enter' && openDetail(h)}>
          {#if h.icon_url}<img class="icon" src={h.icon_url} alt="" />{:else}<div class="icon"></div>{/if}
          <div class="text">
            <div class="line"><span class="title">{h.title}</span> <span class="muted small">by {h.author}</span></div>
            <div class="desc">{h.description}</div>
            <div class="chips">
              {#each (h.display_categories ?? []).slice(0, 5) as c}<span class="chip">{c}</span>{/each}
            </div>
          </div>
          <div class="stats muted small">
            <span title="다운로드">⬇ {n(h.downloads)}</span>
            <span title="팔로우">♥ {n(h.follows)}</span>
            <span title="업데이트">{ago(h.date_modified)}</span>
            <button
              class:primary={!inProject(h.project_id)}
              disabled={app.busy || inProject(h.project_id)}
              onclick={(e) => {
                e.stopPropagation();
                add(h.project_id);
              }}>{inProject(h.project_id) ? '들어 있음' : '넣기'}</button>
          </div>
        </div>
      {:else}
        {#if !loading}<div class="empty">찾은 것이 없어요.</div>{/if}
      {/each}
      {#if pages > 1}
        <div class="pager">
          <button class="ghost" disabled={page === 0} onclick={() => (page = page - 1)}>‹ 이전</button>
          <span class="muted small">{page + 1} / {pages.toLocaleString()}</span>
          <button class="ghost" disabled={page + 1 >= pages} onclick={() => (page = page + 1)}>다음 ›</button>
        </div>
      {/if}
    </section>

    {#if detail}
      {@const pg = detail.page}
      <section class="detail">
        <div class="d-head">
          {#if detail.hit.icon_url}<img class="icon big" src={detail.hit.icon_url} alt="" />{/if}
          <div class="grow">
            <div class="title big">{detail.hit.title}</div>
            <div class="muted small">by {detail.hit.author} · ⬇ {n(detail.hit.downloads)} · ♥ {n(detail.hit.follows)}{pg?.license ? ` · ${pg.license.id}` : ''}</div>
          </div>
          <button class="icon-btn" title="닫기" onclick={() => (detail = null)}>✕</button>
        </div>
        <div class="desc">{detail.hit.description}</div>
        <div class="row gap">
          <button class="primary" disabled={app.busy || inProject(detail.hit.project_id)} onclick={() => add(detail!.hit.project_id)}>
            {inProject(detail.hit.project_id) ? '들어 있음' : '맞는 판으로 넣기'}
          </button>
          <button class="ghost" onclick={() => openUrl(`https://modrinth.com/${detail!.hit.project_type}/${detail!.hit.slug}`)}>Modrinth에서 보기</button>
          {#if pg?.source_url}<button class="ghost" onclick={() => openUrl(pg.source_url!)}>소스</button>{/if}
        </div>
        <div class="tabs">
          <button class:active={tab === 'about'} onclick={() => (tab = 'about')}>소개</button>
          <button class:active={tab === 'gallery'} onclick={() => (tab = 'gallery')} disabled={!pg?.gallery?.length}>갤러리 {pg?.gallery?.length ?? ''}</button>
          <button class:active={tab === 'versions'} onclick={() => (tab = 'versions')}>버전 {detail.versions?.length ?? ''}</button>
        </div>
        <div class="d-body">
          {#if !pg}
            <div class="muted small">불러오는 중…</div>
          {:else if tab === 'about'}
            <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
            <div class="md" onclick={linkClicks}>{@html markdown(pg.body)}</div>
          {:else if tab === 'gallery'}
            <div class="gallery">
              {#each pg.gallery as g}
                <figure><img src={g.url} alt={g.title ?? ''} loading="lazy" />{#if g.title}<figcaption class="muted small">{g.title}</figcaption>{/if}</figure>
              {/each}
            </div>
          {:else}
            <label class="check small"><input type="checkbox" bind:checked={onlyFit} /> 이 서버에 맞는 판만 (게임 {p.minecraft}{loaders.length ? ` · ${loaders.join(', ')}` : ''})</label>
            {#each detail.versions ?? [] as v (v.id)}
              <div class="ver">
                <div class="row gap">
                  <span class="mono grow">{v.version_number}</span>
                  {#if v.version_type !== 'release'}<span class="chip warn">{v.version_type}</span>{/if}
                  <span class="muted small">{v.loaders.join(', ')} · {v.game_versions.slice(-3).join(', ')}</span>
                  <span class="muted small">{v.date_published.slice(0, 10)}</span>
                  <button class="ghost" onclick={() => (openLog = openLog === v.id ? null : v.id)}>변경 내역</button>
                  <button class="ghost" disabled={app.busy || inProject(detail!.hit.project_id)} onclick={() => add(detail!.hit.project_id, v.id)}>이 판 넣기</button>
                </div>
                {#if v.dependencies.some((d) => d.dependency_type === 'required' || d.dependency_type === 'incompatible')}
                  <div class="muted small deps">
                    {#if v.dependencies.some((d) => d.dependency_type === 'required')}필요: {v.dependencies.filter((d) => d.dependency_type === 'required').length}개{/if}
                    {#if v.dependencies.some((d) => d.dependency_type === 'incompatible')} · 함께 못 씀: {v.dependencies.filter((d) => d.dependency_type === 'incompatible').length}개{/if}
                  </div>
                {/if}
                {#if openLog === v.id}
                  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
                  <div class="md log" onclick={linkClicks}>{@html markdown(v.changelog || '변경 내역이 없어요.')}</div>
                {/if}
              </div>
            {:else}
              <div class="muted small">이 조건에 맞는 판이 없어요.</div>
            {/each}
          {/if}
        </div>
      </section>
    {/if}
  </div>
</div>

<style>
  .browser {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-height: 0;
  }
  .top {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px;
    border-radius: 16px;
    position: sticky;
    top: 0;
    z-index: 2;
  }
  .top input {
    background: transparent;
    border-color: transparent;
    box-shadow: none;
  }
  .kinds {
    display: flex;
    gap: 2px;
    padding: 3px;
    border-radius: 12px;
    background: var(--field);
  }
  .kind {
    padding: 5px 12px;
    font-size: 13px;
    background: transparent;
    color: var(--muted);
    border-radius: 9px;
  }
  .kind.active {
    background: var(--glass-strong);
    color: var(--text);
    font-weight: 600;
  }
  .confirm,
  .suggest {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .body {
    display: grid;
    grid-template-columns: 200px minmax(0, 1fr) auto;
    gap: 14px;
    align-items: start;
  }
  .body.with-detail {
    grid-template-columns: minmax(0, 1fr) auto;
  }
  .filters.hidden {
    display: none;
  }
  .filters {
    display: flex;
    flex-direction: column;
    gap: 3px;
    position: sticky;
    top: 60px;
    max-height: calc(100vh - 220px);
    overflow-y: auto;
    padding-right: 4px;
  }
  .f-title {
    margin: 10px 0 2px;
    font-size: 12px;
    font-weight: 600;
    color: var(--muted);
  }
  .check {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
  }
  .tag {
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 4px 8px;
    font-size: 13px;
    text-align: left;
    background: transparent;
    color: var(--muted);
    border-radius: 8px;
    text-transform: capitalize;
  }
  .tag.on {
    background: var(--accent-soft);
    color: var(--accent-ink);
    font-weight: 600;
  }
  .ti {
    display: inline-flex;
    width: 15px;
    height: 15px;
  }
  .ti :global(svg) {
    width: 15px;
    height: 15px;
  }
  .results {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
  }
  .card {
    display: flex;
    gap: 12px;
    padding: 12px;
    border-radius: 14px;
    background: var(--surface);
    border: 1px solid var(--glass-border);
    cursor: pointer;
    transition: background 0.12s;
  }
  .card:hover,
  .card.sel {
    background: var(--glass);
  }
  .card.sel {
    border-color: var(--accent);
  }
  .icon {
    width: 56px;
    height: 56px;
    border-radius: 12px;
    flex: none;
    background: var(--glass);
    object-fit: cover;
  }
  .icon.big {
    width: 64px;
    height: 64px;
  }
  .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .title {
    font-weight: 700;
  }
  .title.big {
    font-size: 18px;
  }
  .desc {
    font-size: 13px;
    color: var(--muted);
    overflow: hidden;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .chips .chip {
    text-transform: capitalize;
  }
  .stats {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 4px;
    flex: none;
  }
  .pager {
    display: flex;
    justify-content: center;
    align-items: center;
    gap: 12px;
    padding: 6px;
  }
  .detail {
    width: 440px;
    position: sticky;
    top: 60px;
    max-height: calc(100vh - 220px);
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 14px;
    border-radius: 16px;
    background: var(--solid);
    border: 1px solid var(--glass-border);
    box-shadow: var(--shadow-float);
  }
  .d-head {
    display: flex;
    gap: 12px;
    align-items: center;
  }
  .row.gap {
    display: flex;
    gap: 8px;
    align-items: center;
    flex-wrap: wrap;
  }
  .tabs {
    display: flex;
    gap: 4px;
    border-bottom: 1px solid var(--separator);
  }
  .tabs button {
    background: transparent;
    color: var(--muted);
    border-radius: 8px 8px 0 0;
    padding: 6px 12px;
  }
  .tabs button.active {
    color: var(--text);
    font-weight: 600;
    box-shadow: inset 0 -2px 0 var(--accent);
  }
  .d-body {
    overflow-y: auto;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .md {
    font-size: 13.5px;
    line-height: 1.6;
    overflow-wrap: anywhere;
  }
  .md :global(img) {
    max-width: 100%;
    height: auto;
    border-radius: 8px;
  }
  .md :global(a) {
    color: var(--accent-ink);
  }
  .md :global(pre),
  .md :global(code) {
    font-family: var(--mono);
    font-size: 12px;
    white-space: pre-wrap;
  }
  .md.log {
    padding: 8px 10px;
    border-radius: 10px;
    background: var(--field);
  }
  .gallery {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .gallery img {
    width: 100%;
    border-radius: 10px;
  }
  .ver {
    padding: 8px 0;
    border-bottom: 1px solid var(--separator);
  }
  .deps {
    margin-top: 2px;
  }
  .danger {
    color: var(--danger);
  }
</style>
