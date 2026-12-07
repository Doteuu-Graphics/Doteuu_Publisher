<script lang="ts">
  import { onMount } from 'svelte';
  import { call, CLIENT, saveText, targetName } from '../lib/api';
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
    /** "내 파일 넣기"로 넣은 jar */
    own?: boolean;
  }
  interface Candidate {
    entry: string;
    format: Format;
    keys: number;
    korean?: string;
    recommended: boolean;
    patchEntry: string;
    dataPath: string;
    /** AI에게 돌려 달라고 할 파일 이름 (원본과 같은 확장자, ko_kr·_KR) */
    aiFile: string;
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
  let filter = $state<'all' | 'todo' | 'done' | 'imported' | 'check'>('todo');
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
    importInfo = null;
    importedKeys = new Set();
    changedKeys = new Set();
    aiNote = '';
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
      if (filter === 'imported' && !importedKeys.has(r.key)) return false;
      if (filter === 'check' && !placeholderProblem(r)) return false;
      if (!search) return true;
      const q = search.toLowerCase();
      return r.key.toLowerCase().includes(q) || r.source.toLowerCase().includes(q) || (values[r.key] ?? '').includes(search);
    }),
  );
  const pageRows = $derived(visible.slice(page * PAGE, page * PAGE + PAGE));
  const progress = $derived(rows.length ? Math.round((rows.filter(done).length / rows.length) * 100) : 0);
  const candidates = $derived((scan?.candidates ?? []).filter((c) => showAll || c.recommended));
  const modeLabel = { pack: '언어 팩', patch: '파일에 직접', data: '별도 파일' } as const;
  // 같은 모드·플러그인은 한 줄로 묶고, 들어간 곳(클라이언트·서버)은 칩으로 고른다
  const groups = $derived(
    Object.values(
      overview.reduce<Record<string, Overview[]>>((acc, o) => {
        (acc[o.itemId] ??= []).push(o);
        return acc;
      }, {}),
    ),
  );
  const translated = (o: Overview) => o.units.reduce((n, u) => n + u.translated, 0);

  // ---- AI로 번역: 원본 받기 → AI에 맡기기 → 돌려받은 파일 올리기 → 확인·수정 → 저장 ----
  interface Imported {
    strings: Record<string, string>;
    unchanged: string[];
    unknown: string[];
    missing: string[];
  }
  let importInput = $state<HTMLInputElement | null>(null);
  let importInfo = $state<{ name: string; imported: number; changed: number; unchanged: number; unknown: number; missing: number } | null>(null);
  let importedKeys = $state(new Set<string>());
  let changedKeys = $state(new Set<string>());
  let aiNote = $state('');

  const FORMAT_NAME = { json: 'JSON', yaml: 'YAML', properties: 'Java properties' } as const;

  function promptText(): string {
    if (!selected || !candidate) return '';
    const what = selected.target === CLIENT ? '모드' : '플러그인';
    const original = candidate.entry.split('/').pop() ?? candidate.entry;
    const ext = original.includes('.') ? original.slice(original.lastIndexOf('.')) : '';
    return [
      `다음은 마인크래프트 ${what} "${selected.name}"의 언어 파일(${candidate.entry}, ${FORMAT_NAME[candidate.format]} 형식)입니다.`,
      '안의 문장(값)만 자연스러운 한국어로 번역해 주세요.',
      '',
      '지켜 주세요:',
      '- 키 이름, 파일 구조, 들여쓰기, 주석은 그대로 둡니다. 키를 번역하거나 빼거나 더하지 않습니다.',
      '- 자리표시자와 서식 코드는 글자 하나 바꾸지 않고 그대로 둡니다. 예: %s %d %1$s %% {0} {player} §a &a &l <red> </red> <gradient:#fff:#000> \\n',
      '- 자리표시자 순서는 한국어 어순에 맞게 바꿔도 되지만 개수는 같아야 합니다.',
      '- 게임 용어는 마인크래프트 한국어판 공식 번역을 따릅니다(예: Creeper → 크리퍼, Nether → 네더, Enchantment → 마법 부여).',
      '- 버튼·메뉴는 짧게, 안내 문장은 해요체로 씁니다.',
      '',
      '돌려주는 방법:',
      `- 번역을 모두 반영한 결과를 내려받을 수 있는 파일 하나로 만들어 주세요. 파일 이름은 ${candidate.aiFile} 입니다(원본 ${original}과 같은 ${ext} 확장자).`,
      `- 파일에는 설명 없이 원본과 같은 ${FORMAT_NAME[candidate.format]} 형식의 내용 전체만 넣습니다. 원본의 키를 하나도 빠뜨리지 말고, 중간을 생략하거나 "..."로 줄이지 않습니다.`,
      '- 파일을 만들 수 없다면 코드 블록 하나에 파일 내용 전체만 넣어 주세요.',
    ].join('\n');
  }

  async function sourceFile(): Promise<{ fileName: string; text: string } | undefined> {
    if (!selected || !candidate) return;
    return app.run(() =>
      call<{ fileName: string; text: string }>('l10n.source', {
        projectId: p.id,
        itemId: selected!.itemId,
        target: selected!.target,
        entry: candidate!.entry,
      }),
    );
  }

  async function downloadSource() {
    const f = await sourceFile();
    if (!f || !selected) return;
    const safe = selected.name.replace(/[^\p{L}\p{N}._-]+/gu, '_');
    try {
      const where = await saveText(`${safe}-${f.fileName}`, f.text);
      if (where) aiNote = `원본을 저장했어요: ${where}. AI에 안내문과 함께 주면 ${candidate?.aiFile ?? '번역'} 파일로 돌려줘요. 그 파일을 올리세요.`;
    } catch (e) {
      aiNote = `저장하지 못했어요: ${e instanceof Error ? e.message : String(e)}. 안내문+원본 복사를 써 주세요.`;
    }
  }

  async function copy(text: string, what: string) {
    try {
      await navigator.clipboard.writeText(text);
      aiNote = `${what} 복사했어요. AI 대화창에 붙여 넣으세요.`;
    } catch {
      aiNote = '복사하지 못했어요. 원본 받기를 써 주세요.';
    }
  }

  async function copyAll() {
    const f = await sourceFile();
    if (f) copy(`${promptText()}\n\n----- ${f.fileName} -----\n${f.text}`, '안내문과 원본을');
  }

  async function importFile(files: FileList | null) {
    const file = files?.[0];
    if (importInput) importInput.value = '';
    if (!file || !selected || !candidate) return;
    const text = await file.text();
    const r = await app.run(() =>
      call<Imported>('l10n.import', {
        projectId: p.id,
        itemId: selected!.itemId,
        target: selected!.target,
        entry: candidate!.entry,
        text,
      }),
    );
    if (!r) return;
    const changed = new Set<string>();
    for (const [k, v] of Object.entries(r.strings)) {
      if ((values[k] ?? '') !== v) changed.add(k);
      values[k] = v;
    }
    importedKeys = new Set(Object.keys(r.strings));
    changedKeys = changed;
    importInfo = {
      name: file.name,
      imported: importedKeys.size,
      changed: changed.size,
      unchanged: r.unchanged.length,
      unknown: r.unknown.length,
      missing: r.missing.length,
    };
    dirty = dirty || changed.size > 0;
    aiNote = '';
    refilter(rows.some((x) => importedKeys.has(x.key) && placeholderProblem(x)) ? 'check' : 'imported');
  }

  // 자리표시자·서식 코드: 원문과 번역의 개수가 같아야 한다
  const TOKEN = /%(\d+\$)?[-#+0,(]*\d*(\.\d+)?[a-zA-Z%]|\{[^{}\s]*\}|[§&][0-9a-fk-orA-FK-OR]|<\/?[a-zA-Z_:#][^<>]*>|\\n/g;
  const tokens = (s: string) => (s.match(TOKEN) ?? []).map((t) => t.replace(/^%\d+\$/, '%')).sort();
  function placeholderProblem(r: Row): string | null {
    const v = values[r.key];
    if (!v?.trim()) return null;
    const a = tokens(r.source);
    const b = tokens(v);
    if (a.join('\u0000') === b.join('\u0000')) return null;
    const count = (list: string[]) => list.reduce<Record<string, number>>((m, t) => ((m[t] = (m[t] ?? 0) + 1), m), {});
    const ca = count(a);
    const cb = count(b);
    const lost = Object.keys(ca).filter((t) => (cb[t] ?? 0) < ca[t]);
    const added = Object.keys(cb).filter((t) => (ca[t] ?? 0) < cb[t]);
    return [lost.length ? `빠짐: ${lost.join(' ')}` : '', added.length ? `더해짐: ${added.join(' ')}` : ''].filter(Boolean).join(' · ');
  }
</script>

<div class="layout">
  <aside class="glass list">
    {#each groups as g (g[0].itemId)}
      <div class="entry" class:active={selected?.itemId === g[0].itemId}>
        <button class="name" onclick={() => pick(g[0])}>{g[0].name}{#if g[0].own} <span class="chip" title="직접 넣은 jar: 라이선스를 알 수 없어 '파일에 직접'은 재배포 허락을 확인해야 해요">내 파일</span>{/if}</button>
        <div class="targets">
          {#each g as o (o.target)}
            <button
              class="tchip"
              class:on={selected?.itemId === o.itemId && selected?.target === o.target}
              title={o.version}
              onclick={() => pick(o)}
            >
              {targetName(p, o.target)}{#if translated(o)}<span class="done">{translated(o)}</span>{/if}
            </button>
          {/each}
        </div>
      </div>
    {:else}
      <p class="muted small pad">모드·플러그인을 먼저 넣으세요.</p>
    {/each}
  </aside>

  <section class="main">
    {#if !selected}
      <div class="empty intro">
        <strong>왼쪽에서 번역할 모드·플러그인을 고르세요</strong>
        <div class="modes">
          <div title="클라이언트 모드의 번역을 한국어 팩 모드 하나로 모아 보내요. 원본은 Modrinth에서 그대로 받아요. (Fabric API 필요)">
            <b>언어 팩</b><span>원본은 그대로</span>
          </div>
          <div title="번역을 넣은 복사본을 배포해요. 라이선스가 허락하거나 제작자 허락을 받은 경우만.">
            <b>파일에 직접</b><span>라이선스 허락 시</span>
          </div>
          <div title="플러그인 메시지 파일처럼 서버 폴더에 따로 두는 파일로 보내요.">
            <b>별도 파일</b><span>서버 메시지 등</span>
          </div>
        </div>
      </div>
    {:else if !scan}
      <div class="glass card muted">파일을 받아 살펴보는 중…</div>
    {:else}
      <div class="glass card">
        <div class="row">
          <h2 class="grow" title={selected.version}>{selected.name}</h2>
          <span class="chip" class:accent={selected.target === CLIENT}>{targetName(p, selected.target)}</span>
          <span class="chip" class:warn={!scan.patchAllowed} title={scan.patchAllowed ? '고친 파일을 다시 배포해도 되는 라이선스예요.' : '고친 파일의 재배포는 제작자 허락이 필요해요.'}>{scan.license ?? '라이선스 모름'}</span>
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
              {#if c.korean}<span class="chip accent" title="이미 한국어 파일이 있어요">한국어</span>{/if}
              {#if unit}<span class="chip">{modeLabel[unit.mode]} {unit.translated}</span>{/if}
            </button>
          {/each}
        </div>
        {#if scan.candidates.some((c) => !c.recommended)}
          <label class="row small muted"><input type="checkbox" bind:checked={showAll} /> 다른 텍스트 파일도 보기</label>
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
              <span class="grow"></span>
            {/if}
          </div>
          {#if mode === 'patch' && !scan.patchAllowed}
            <label class="note warn row">
              <input type="checkbox" bind:checked={permission} onchange={() => (dirty = true)} />
              제작자에게 재배포 허락을 받았어요
            </label>
          {/if}

          <div class="ai">
            <div class="row wrap">
              <b>AI로 번역</b>
              <span class="muted small grow">
                ① 원본 받기 → ② ChatGPT·Claude 같은 AI에 안내문과 함께 주기 → ③ AI가 만든 <span class="mono">{candidate.aiFile}</span> 파일 올리기 → ④ 확인·수정 후 저장
              </span>
            </div>
            <div class="row wrap">
              <button onclick={downloadSource} disabled={app.busy}>원본 받기</button>
              <button onclick={() => copy(promptText(), '안내문을')}>AI 안내문 복사</button>
              <button onclick={copyAll} disabled={app.busy} title="작은 파일은 이것 하나로 대화창에 붙여 넣으면 돼요">안내문+원본 복사</button>
              <span class="grow"></span>
              <button class="primary" onclick={() => importInput?.click()} disabled={app.busy}>번역 파일 올리기</button>
              <input
                bind:this={importInput}
                type="file"
                accept=".json,.yml,.yaml,.properties,.lang,.txt"
                hidden
                onchange={(e) => importFile(e.currentTarget.files)}
              />
            </div>
            {#if aiNote}<p class="small muted">{aiNote}</p>{/if}
            {#if importInfo}
              <p class="small note ok">
                {importInfo.name}에서 번역 {importInfo.imported}줄을 가져왔어요(바뀐 줄 {importInfo.changed}).
                {#if importInfo.unchanged}영어 그대로 {importInfo.unchanged}줄.{/if}
                {#if importInfo.missing}파일에 없는 키 {importInfo.missing}개(번역 안 됨으로 남아요).{/if}
                {#if importInfo.unknown}원본에 없는 키 {importInfo.unknown}개는 버렸어요.{/if}
                아직 저장하지 않았어요 — 확인하고 고친 뒤 <b>저장</b>을 눌러 주세요.
              </p>
            {/if}
          </div>

          <div class="row wrap tools">
            <div class="seg">
              <button class:on={filter === 'todo'} onclick={() => refilter('todo')}>번역 안 됨</button>
              <button class:on={filter === 'done'} onclick={() => refilter('done')}>번역됨</button>
              <button class:on={filter === 'all'} onclick={() => refilter('all')}>전체</button>
              {#if importedKeys.size}
                <button class:on={filter === 'imported'} onclick={() => refilter('imported')}>가져온 것 {importedKeys.size}</button>
              {/if}
              {#if rows.some((x) => placeholderProblem(x))}
                <button class:on={filter === 'check'} onclick={() => refilter('check')} title="자리표시자·서식 코드가 원문과 다른 줄">확인 필요 {rows.filter((x) => placeholderProblem(x)).length}</button>
              {/if}
            </div>
            <input class="grow" placeholder="찾기 (키·원문·번역)" bind:value={search} oninput={() => (page = 0)} />
            {#if rows.some((r) => r.existing)}<button onclick={fillExisting}>기존 한국어 채우기</button>{/if}
            <div class="progress" title="번역된 비율"><div style:width="{progress}%"></div></div>
            <span class="small">{progress}%</span>
          </div>

          <div class="rows">
            {#each pageRows as r (r.key)}
              {@const problem = placeholderProblem(r)}
              <div class="tr" class:changed={changedKeys.has(r.key)}>
                <div class="src">
                  <span class="mono key">{r.key}{#if changedKeys.has(r.key)} <span class="chip accent">가져옴</span>{/if}</span>
                  <span>{r.source}</span>
                  {#if problem}<span class="chip warn" title="자리표시자·서식 코드가 원문과 달라요">{problem}</span>{/if}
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
  .ai {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 12px;
    border-radius: var(--radius-sm);
    background: var(--glass);
  }
  .ai p {
    margin: 0;
  }
  .tr.changed {
    box-shadow: inset 3px 0 0 var(--accent);
  }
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
  .entry {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 8px 8px 10px;
    border-radius: var(--radius-sm);
  }
  .entry.active {
    background: var(--glass);
  }
  .name {
    background: transparent;
    padding: 0 4px;
    text-align: left;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .name:hover:not(:disabled) {
    background: transparent;
    color: var(--accent-ink);
  }
  .targets {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .tchip {
    font-size: 12px;
    padding: 2px 9px;
    border-radius: 999px;
    color: var(--muted);
    display: inline-flex;
    gap: 5px;
    align-items: center;
  }
  .tchip.on {
    background: var(--accent-soft);
    color: var(--accent-ink);
    font-weight: 600;
  }
  .done {
    color: var(--accent-ink);
    font-weight: 700;
  }
  .pad {
    padding: 8px;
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
  .intro {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 16px;
    padding: 40px 20px;
  }
  .intro strong {
    color: var(--text);
    font-weight: 600;
  }
  .modes {
    display: flex;
    gap: 8px;
  }
  .modes div {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 10px 16px;
    min-width: 130px;
    border-radius: 12px;
    background: var(--surface);
    cursor: help;
  }
  .modes b {
    color: var(--text);
    font-weight: 600;
  }
  .modes span {
    font-size: 12.5px;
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
