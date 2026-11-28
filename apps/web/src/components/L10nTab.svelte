<script lang="ts">
  import { onMount } from 'svelte';
  import { call, CLIENT, targetName } from '../lib/api';
  import { app } from '../lib/state.svelte';

  const p = $derived(app.current!);

  type Mode = 'pack' | 'patch' | 'data';
  type Format = 'json' | 'properties' | 'yaml';
  interface UnitSummary {
    entry: string;
    mode: Mode;
    out: string;
    translated: number;
  }
  interface Overview {
    itemId: string;
    name: string;
    target: string;
    version: string;
    license?: string;
    patchAllowed: boolean;
    units: UnitSummary[];
  }
  interface Candidate {
    entry: string;
    format: Format;
    keys: number;
    korean?: string;
    recommended: boolean;
    patchEntry: string;
    dataPath: string;
  }
  interface Unit {
    entry: string;
    format: Format;
    mode: Mode;
    out: string;
    permission: boolean;
    strings: Record<string, string>;
  }
  interface Row {
    key: string;
    source: string;
    existing?: string;
    value?: string;
  }

  let overview = $state<Overview[]>([]);
  let selected = $state<Overview | null>(null);
  let scan = $state<{ candidates: Candidate[]; pluginName?: string; license?: string; patchAllowed: boolean } | null>(null);
  let showAll = $state(false);

  // 편집기
  let candidate = $state<Candidate | null>(null);
  let rows = $state<Row[]>([]);
  let values = $state<Record<string, string>>({});
  let mode = $state<Mode>('pack');
  let out = $state('');
  let permission = $state(false);
  let filter = $state<'all' | 'todo' | 'done'>('todo');
  let search = $state('');
  let page = $state(0);
  let dirty = $state(false);
  let saved = $state('');
  const PAGE = 80;

  async function loadOverview() {
    const r = await app.run(() => call<Overview[]>('l10n.overview', { projectId: p.id }));
    if (r) overview = r;
  }
  onMount(loadOverview);

  async function pick(o: Overview) {
    selected = o;
    scan = null;
    candidate = null;
    const r = await app.run(() =>
      call<{ info: { candidates: Candidate[]; pluginName?: string }; license?: string; patchAllowed: boolean }>('l10n.scan', {
        projectId: p.id,
        itemId: o.itemId,
        target: o.target,
      }),
    );
    if (r) scan = { ...r.info, license: r.license, patchAllowed: r.patchAllowed };
  }

  async function openFile(c: Candidate) {
    if (!selected) return;
    const r = await app.run(() =>
      call<{ rows: Row[]; unit: Unit | null }>('l10n.open', {
        projectId: p.id,
        itemId: selected!.itemId,
        target: selected!.target,
        entry: c.entry,
      }),
    );
    if (!r) return;
    candidate = c;
    rows = r.rows;
    values = Object.fromEntries(r.rows.filter((x) => x.value).map((x) => [x.key, x.value!]));
    const packable = selected.target === CLIENT && c.format === 'json';
    mode = r.unit?.mode ?? (packable ? 'pack' : scan?.patchAllowed ? 'patch' : 'data');
    out = r.unit?.out || (mode === 'data' ? c.dataPath : c.patchEntry);
    permission = r.unit?.permission ?? false;
    refilter('todo');
    dirty = false;
    saved = '';
  }

  function setMode(m: Mode) {
    mode = m;
    if (candidate) out = m === 'data' ? candidate.dataPath : m === 'patch' ? candidate.patchEntry : '';
    dirty = true;
  }

  function fillExisting() {
    for (const r of rows) if (r.existing && !values[r.key]) values[r.key] = r.existing;
    dirty = true;
  }

  async function save() {
    if (!selected || !candidate) return;
    const strings = Object.fromEntries(Object.entries(values).filter(([, v]) => v.trim()));
    const unit: Unit = { entry: candidate.entry, format: candidate.format, mode, out, permission, strings };
    const r = await app.run(() => call<Unit>('l10n.save', { projectId: p.id, itemId: selected!.itemId, target: selected!.target, unit }));
    if (r) {
      dirty = false;
      saved = `저장했어요 · ${Object.keys(r.strings).length}개 번역`;
      await loadOverview();
    }
  }

  async function removeUnit(o: Overview, entry: string) {
    await app.run(() => call('l10n.remove', { projectId: p.id, itemId: o.itemId, target: o.target, entry }));
    if (candidate?.entry === entry) candidate = null;
    await loadOverview();
  }

  const done = (r: Row) => !!(values[r.key]?.trim() || r.existing);
  // 거르기는 고른 순간의 상태로: 입력하는 동안 줄이 사라지지 않게
  let doneKeys = $state(new Set<string>());
  function refilter(f: typeof filter = filter) {
    filter = f;
    page = 0;
    doneKeys = new Set(rows.filter(done).map((r) => r.key));
  }
  const visible = $derived(
    rows.filter((r) => {
      if (filter === 'todo' && doneKeys.has(r.key)) return false;
      if (filter === 'done' && !doneKeys.has(r.key)) return false;
      if (!search) return true;
      const q = search.toLowerCase();
      return r.key.toLowerCase().includes(q) || r.source.toLowerCase().includes(q) || (values[r.key] ?? '').includes(search);
    }),
  );
  const pageRows = $derived(visible.slice(page * PAGE, page * PAGE + PAGE));
  const progress = $derived(rows.length ? Math.round((rows.filter(done).length / rows.length) * 100) : 0);
  const candidates = $derived((scan?.candidates ?? []).filter((c) => showAll || c.recommended));
  const modeLabel = { pack: '언어 팩', patch: '파일에 직접', data: '별도 파일' } as const;
</script>

<div class="layout">
  <aside class="glass list">
    <div class="list-head">
      <h3>한글화</h3>
      <button class="ghost small" onclick={loadOverview}>새로 고침</button>
    </div>
    {#each overview as o (o.itemId + o.target)}
      <button class="entry" class:active={selected?.itemId === o.itemId && selected?.target === o.target} onclick={() => pick(o)}>
        <span class="row">
          <strong class="grow">{o.name}</strong>
          <span class="chip" class:accent={o.target === CLIENT}>{targetName(p, o.target)}</span>
        </span>
        <span class="muted small">{o.version}</span>
        {#each o.units as u}
          <span class="small unit">{modeLabel[u.mode]} · {u.translated}개</span>
        {/each}
      </button>
    {:else}
      <p class="muted small">모드·플러그인을 먼저 넣으세요.</p>
    {/each}
  </aside>

  <section class="main">
    {#if !selected}
      <div class="glass card intro">
        <h2>모드·플러그인 한글화</h2>
        <p class="muted">
          왼쪽에서 하나를 고르면 파일을 받아 번역할 수 있는 글을 찾아요. 번역은 이렇게 내보낼 수 있어요.
        </p>
        <ul class="muted small">
          <li><strong>언어 팩</strong> — 클라이언트 모드의 번역을 모아 한국어 팩 모드 하나로 보내요. 원본 파일은 그대로 Modrinth에서 받으니 라이선스 걱정이 없어요. (Fabric API 필요)</li>
          <li><strong>파일에 직접</strong> — 번역을 원본 파일 안에 넣은 복사본을 배포해요. 라이선스가 허락하거나 제작자 허락을 받은 경우만.</li>
          <li><strong>별도 파일</strong> — 플러그인 메시지 파일처럼 서버 폴더에 따로 두는 파일로 보내요.</li>
        </ul>
      </div>
    {:else if !scan}
      <div class="glass card muted">파일을 받아 살펴보는 중…</div>
    {:else}
      <div class="glass card">
        <div class="row">
          <h2 class="grow">{selected.name} <span class="muted small">· {targetName(p, selected.target)} · {selected.version}</span></h2>
          <span class="chip" class:warn={!scan.patchAllowed}>라이선스 {scan.license ?? '알 수 없음'}</span>
        </div>
        {#if candidates.length === 0}
          <p class="muted small">번역할 언어 파일을 찾지 못했어요.{#if !showAll && (scan.candidates.length > 0)} 다른 파일도 볼 수 있어요.{/if}</p>
        {/if}
        <div class="files">
          {#each candidates as c (c.entry)}
            {@const unit = selected.units.find((u) => u.entry === c.entry)}
            <button class="file" class:active={candidate?.entry === c.entry} onclick={() => openFile(c)}>
              <span class="mono grow">{c.entry}</span>
              <span class="muted small">{c.keys}줄</span>
              {#if c.korean}<span class="chip accent">한국어 있음</span>{/if}
              {#if unit}<span class="chip">{modeLabel[unit.mode]} {unit.translated}</span>{/if}
            </button>
          {/each}
        </div>
        {#if scan.candidates.some((c) => !c.recommended)}
          <label class="row small muted"><input type="checkbox" bind:checked={showAll} /> 설정 파일 등 다른 텍스트 파일도 보기</label>
        {/if}
      </div>

      {#if candidate}
        <div class="glass card editor">
          <div class="row wrap">
            <div class="seg">
              <button class:on={mode === 'pack'} disabled={!(selected.target === CLIENT && candidate.format === 'json')} onclick={() => setMode('pack')}>언어 팩</button>
              <button class:on={mode === 'patch'} onclick={() => setMode('patch')}>파일에 직접</button>
              <button class:on={mode === 'data'} onclick={() => setMode('data')}>별도 파일</button>
            </div>
            {#if mode !== 'pack'}
              <input class="mono grow" bind:value={out} oninput={() => (dirty = true)} title={mode === 'patch' ? '파일 안의 위치' : '게임·서버 폴더 안의 위치'} />
            {:else}
              <span class="muted small grow">mods/dot-lang-ko_kr.jar 에 모아 보내요</span>
            {/if}
          </div>
          {#if mode === 'patch' && !scan.patchAllowed}
            <label class="note warn row">
              <input type="checkbox" bind:checked={permission} onchange={() => (dirty = true)} />
              이 라이선스는 고친 파일의 재배포를 허락하지 않아요. 제작자에게 허락을 받았을 때만 켜세요.
            </label>
          {/if}

          <div class="row wrap tools">
            <div class="seg">
              <button class:on={filter === 'todo'} onclick={() => refilter('todo')}>번역 안 됨</button>
              <button class:on={filter === 'done'} onclick={() => refilter('done')}>번역됨</button>
              <button class:on={filter === 'all'} onclick={() => refilter('all')}>전체</button>
            </div>
            <input class="grow" placeholder="찾기 (키·원문·번역)" bind:value={search} oninput={() => (page = 0)} />
            {#if rows.some((r) => r.existing)}<button onclick={fillExisting}>기존 한국어 채우기</button>{/if}
            <div class="progress" title="번역된 비율"><div style:width="{progress}%"></div></div>
            <span class="small">{progress}%</span>
          </div>

          <div class="rows">
            {#each pageRows as r (r.key)}
              <div class="tr">
                <div class="src">
                  <span class="mono key">{r.key}</span>
                  <span>{r.source}</span>
                </div>
                <textarea
                  rows={Math.min(4, Math.max(1, Math.ceil(r.source.length / 60)))}
                  placeholder={r.existing ?? '한국어로'}
                  value={values[r.key] ?? ''}
                  oninput={(e) => {
                    values[r.key] = e.currentTarget.value;
                    dirty = true;
                  }}
                ></textarea>
              </div>
            {:else}
              <p class="muted small">보일 줄이 없어요.</p>
            {/each}
          </div>
          <div class="row">
            <button class="ghost" disabled={page === 0} onclick={() => page--}>이전</button>
            <span class="small muted">{visible.length ? page * PAGE + 1 : 0}–{Math.min(visible.length, (page + 1) * PAGE)} / {visible.length}</span>
            <button class="ghost" disabled={(page + 1) * PAGE >= visible.length} onclick={() => page++}>다음</button>
            <span class="grow"></span>
            {#if saved && !dirty}<span class="small ok-text">{saved}</span>{/if}
            {#if selected.units.some((u) => u.entry === candidate?.entry)}
              <button class="ghost danger" onclick={() => removeUnit(selected!, candidate!.entry)}>번역 지우기</button>
            {/if}
            <button class="primary" onclick={save} disabled={app.busy || !dirty}>저장</button>
          </div>
        </div>
      {/if}
    {/if}
  </section>
</div>

<style>
  .layout {
    display: grid;
    grid-template-columns: 280px 1fr;
    gap: 14px;
    align-items: start;
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 12px;
    border-radius: var(--radius);
    max-height: calc(100vh - 190px);
    overflow-y: auto;
    position: sticky;
    top: 0;
  }
  .list-head {
    display: flex;
    align-items: center;
    padding: 2px 6px 8px;
  }
  .list-head h3 {
    flex: 1;
  }
  .entry {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    text-align: left;
    gap: 2px;
    background: transparent;
    padding: 8px 10px;
  }
  .entry.active {
    background: var(--glass-strong);
  }
  .unit {
    color: var(--accent-ink);
  }
  .main {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
  }
  .card {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .intro p,
  .intro ul {
    margin: 0;
  }
  .intro li {
    margin: 6px 0;
  }
  .files {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .file {
    display: flex;
    gap: 10px;
    align-items: center;
    text-align: left;
    background: transparent;
    padding: 6px 10px;
  }
  .file.active {
    background: var(--accent-soft);
  }
  .wrap {
    flex-wrap: wrap;
  }
  .seg {
    display: inline-flex;
    background: var(--glass);
    border-radius: var(--radius-sm);
    padding: 3px;
    gap: 2px;
  }
  .seg button {
    background: transparent;
    padding: 5px 12px;
    font-size: 13px;
    color: var(--muted);
  }
  .seg button.on {
    background: var(--surface);
    color: var(--text);
    font-weight: 600;
  }
  .progress {
    width: 90px;
    height: 6px;
    border-radius: 3px;
    background: var(--glass-strong);
    overflow: hidden;
  }
  .progress div {
    height: 100%;
    background: var(--accent);
  }
  .rows {
    display: flex;
    flex-direction: column;
  }
  .tr {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
    padding: 8px 0;
    border-top: 1px solid var(--separator);
  }
  .src {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    word-break: break-word;
  }
  .key {
    color: var(--muted);
    font-size: 11.5px;
  }
  textarea {
    resize: vertical;
    min-height: 34px;
  }
  .ok-text {
    color: var(--ok);
  }
</style>
