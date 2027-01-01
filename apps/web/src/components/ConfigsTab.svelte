<script module lang="ts">
  // 저장하지 않은 글은 탭을 옮겨 다녀도 남는다 (프로그램을 끄면 사라진다)
  const drafts = new Map<string, string>();
</script>

<script lang="ts">
  // 서버 설정: 서버 엔진이 보낸 모드·플러그인 설정을 읽고 고친다 (Core HOSTING.md H-008)
  import { onMount } from 'svelte';
  import { call, formatSize, type Project } from '../lib/api';
  import { diffLines } from '../lib/diff';
  import { app } from '../lib/state.svelte';
  import { when, work } from '../lib/work.svelte';

  type State = 'server' | 'edited' | 'applied' | 'changed' | 'missing' | 'elsewhere';
  interface Row {
    path: string;
    size: number;
    server: string | null;
    own: string | null;
    itemId: string | null;
    state: State;
    pack: boolean;
  }
  interface List {
    at: string | null;
    sentAt: string | null;
    rows: Row[];
    left: { path: string; reason: string }[];
  }
  interface Text {
    text: string;
    crlf: boolean;
  }
  interface Version {
    who: 'server' | 'own';
    commit: string;
    at: string;
  }

  const p = $derived(app.current!);
  const hasWork = $derived(!!app.dist?.work);

  let target = $state(app.current!.targets[0]?.id ?? '');
  let list = $state<List | null>(null);
  let loading = $state(false);
  let query = $state('');
  let only = $state(false);

  // ---- 열린 파일 ----
  let openPath = $state<string | null>(null);
  /** 열 때의 내용 (고친 것이 있으면 그것, 없으면 서버 것) */
  let saved = $state<Text | null>(null);
  /** 서버가 보낸 내용 */
  let fromServer = $state<Text | null>(null);
  let text = $state('');
  let view = $state<'edit' | 'diff' | 'history'>('edit');
  let problem = $state<{ line: number; message: string } | null>(null);
  let history = $state<Version[] | null>(null);
  let note = $state('');
  let area = $state<HTMLTextAreaElement>();
  let seq = 0;

  const WHY: Record<string, string> = {
    secret: '비밀값이 들어 있어요',
    engine: '서버 엔진이 맞추는 값이 있어요',
    encoding: 'UTF-8 글자가 아니에요',
    large: '1MB보다 커요',
  };
  const LABEL: Record<State, string> = {
    server: '',
    edited: '고침',
    applied: '서버에 적용됨',
    changed: '서버에서 또 바뀜',
    missing: '서버에 없음',
    elsewhere: '파일 탭에서 보냄',
  };

  const q = (extra: Record<string, unknown> = {}) => ({ projectId: p.id, target, ...extra });
  const keyOf = (path: string) => `${p.id}/${target}/${path}`;
  const row = $derived(list?.rows.find((r) => r.path === openPath) ?? null);
  const dirty = $derived(saved !== null && text !== saved.text);

  /** `config/모드/…`, `plugins/플러그인/…`은 그 이름으로 묶는다 */
  function groupOf(path: string) {
    const parts = path.split('/');
    if (parts.length > 2 && ['config', 'plugins', 'defaultconfigs'].includes(parts[0])) return parts[1];
    return parts.length > 1 ? `${parts[0]}/` : '서버 폴더';
  }
  const nameIn = (path: string) => {
    const parts = path.split('/');
    return parts.slice(parts.length > 2 && ['config', 'plugins', 'defaultconfigs'].includes(parts[0]) ? 2 : parts.length > 1 ? 1 : 0).join('/');
  };
  const groups = $derived.by(() => {
    const want = query.trim().toLowerCase();
    const map = new Map<string, Row[]>();
    for (const r of list?.rows ?? []) {
      if (want && !r.path.toLowerCase().includes(want)) continue;
      if (only && !r.itemId) continue;
      const g = groupOf(r.path);
      if (!map.has(g)) map.set(g, []);
      map.get(g)!.push(r);
    }
    return [...map].sort(([a], [b]) => a.localeCompare(b));
  });
  const mine = $derived(list?.rows.filter((r) => r.itemId) ?? []);
  const waiting = $derived(mine.filter((r) => r.state !== 'applied').length);
  const clashes = $derived(mine.filter((r) => r.state === 'changed').length);
  const diff = $derived(view === 'diff' && fromServer ? diffLines(fromServer.text, text) : []);

  async function load() {
    if (!hasWork || !target) return;
    loading = true;
    const t = target;
    const r = await app.run(() => call<List>('configs.list', q()));
    loading = false;
    if (r && t === target) list = r;
  }
  onMount(load);

  function close() {
    openPath = null;
    saved = null;
    fromServer = null;
    history = null;
  }

  function pickTarget() {
    list = null;
    close();
    void load();
  }

  async function open(r: Row) {
    const me = ++seq;
    close();
    note = '';
    problem = null;
    view = 'edit';
    const [server, own] = (await app.run(() =>
      Promise.all([
        r.server ? call<Text>('configs.read', q({ path: r.path, at: list!.at, server: r.server })) : null,
        r.own ? call<Text>('configs.read', q({ path: r.path })) : null,
      ]),
    )) ?? [null, null];
    if (me !== seq || !(own ?? server)) return;
    openPath = r.path;
    fromServer = server;
    saved = own ?? server;
    text = drafts.get(keyOf(r.path)) ?? saved!.text;
    if (r.state === 'changed') view = 'diff';
  }

  function typed() {
    if (!openPath || !saved) return;
    problem = null;
    note = '';
    if (text === saved.text) drafts.delete(keyOf(openPath));
    else drafts.set(keyOf(openPath), text);
  }

  /** 작업 저장소에 바로 커밋해 이 저장이 기록에 남게 한다 */
  async function keep() {
    const id = app.dist?.id;
    if (!id) return;
    for (let i = 0; i < 60 && work.running; i++) await new Promise((r) => setTimeout(r, 500));
    await work.save(id);
  }

  async function save(force = false) {
    if (!row || !saved) return;
    const path = row.path;
    const body = { path, text, crlf: saved.crlf, server: row.server, force };
    const r = await app.run(() => call<{ project?: Project; problem?: NonNullable<typeof problem> }>('configs.save', q(body)));
    if (!r) return;
    problem = r.problem ?? null;
    if (!r.project) return;
    app.replace(r.project);
    drafts.delete(keyOf(path));
    saved = { text: body.text, crlf: saved.crlf };
    history = null;
    note = '저장했어요. 게시한 뒤 서버 엔진에서 "새 배포 확인"으로 적용하세요.';
    void keep();
    await load();
  }

  async function takeServer() {
    if (!fromServer) return;
    text = fromServer.text;
    await save(true);
    view = 'edit';
  }

  async function stop() {
    if (!row?.itemId) return;
    const back = row.pack
      ? '모드팩의 원래 파일로 돌아가요.'
      : '이미 적용한 파일이면, 다음 배포를 적용할 때 서버에서 치워지고 모드가 기본값으로 다시 만들어요. 서버의 지금 내용을 살리려면 "서버 것으로 맞추기"를 쓰세요.';
    if (!confirm(`${row.path}\n퍼블리셔에서 고친 내용을 빼고 더는 보내지 않을까요?\n${back}`)) return;
    const id = row.itemId;
    const path = row.path;
    const r = await app.run(() => call<Project>('items.remove', { projectId: p.id, itemId: id }));
    if (!r) return;
    app.replace(r);
    drafts.delete(keyOf(path));
    close();
    void keep();
    await load();
  }

  async function showHistory() {
    view = 'history';
    if (history || !openPath) return;
    const path = openPath;
    const r = await app.run(() => call<Version[]>('configs.history', q({ path })));
    if (r && path === openPath) history = r;
  }

  async function bring(v: Version) {
    const r = await app.run(() => call<Text>('configs.version', q({ path: openPath, at: v.commit, who: v.who })));
    if (!r) return;
    text = r.text;
    typed();
    view = 'diff';
    note = `${when(v.at)}의 내용을 불러왔어요. 확인하고 저장하세요.`;
  }

  function goTo(line: number) {
    view = 'edit';
    setTimeout(() => {
      if (!area) return;
      const from = text.split('\n').slice(0, line - 1).join('\n').length + (line > 1 ? 1 : 0);
      area.focus();
      area.setSelectionRange(from, from);
      area.scrollTop = Math.max(0, (line - 5) * parseFloat(getComputedStyle(area).lineHeight));
    });
  }

  function keys(e: KeyboardEvent) {
    if ((e.ctrlKey || e.metaKey) && e.key === 's') {
      e.preventDefault();
      if (dirty && !app.busy) void save();
    }
  }
</script>

{#if !hasWork}
  <div class="empty">서버 설정을 불러오려면 프로젝트 설정에서 비공개 작업 저장소를 먼저 정하세요.</div>
{:else}
  <div class="bar">
    {#if p.targets.length > 1}
      <select bind:value={target} onchange={pickTarget} aria-label="서버">
        {#each p.targets as t}<option value={t.id}>{t.name}</option>{/each}
      </select>
    {/if}
    <span class="muted small grow">
      {#if loading && !list}서버가 보낸 설정을 불러오는 중…
      {:else if list?.sentAt}서버가 보냄 · {when(list.sentAt)} · 파일 {list.rows.length}개{mine.length ? ` · 고친 것 ${mine.length}개` : ''}{/if}
    </span>
    <button class="ghost" onclick={load} disabled={app.busy || loading}>다시 불러오기</button>
  </div>

  {#if clashes > 0}
    <div class="note warn gap">고친 뒤 서버에서 또 바뀐 파일이 {clashes}개 있어요. 열어서 비교하고, 서버 것으로 맞추거나 내 내용을 다시 저장하세요.</div>
  {:else if waiting > 0}
    <div class="note gap">고친 파일 {waiting}개는 게시하고 서버 엔진에서 새 배포를 적용해야 서버에 들어가요.</div>
  {/if}

  {#if list && !list.sentAt && list.rows.length === 0}
    <div class="empty">
      아직 서버가 보낸 설정이 없어요.<br />
      서버 엔진에서 이 서버를 한 번 시작한 뒤, 관리 › 배포 연결의 <strong>설정 보내기</strong>를 누르세요.
    </div>
  {:else if list}
    <div class="panes">
      <div class="files">
        <input type="search" placeholder="모드나 파일 이름" bind:value={query} aria-label="설정 파일 찾기" />
        <label class="small"><input type="checkbox" bind:checked={only} /> 고친 것만</label>
        <div class="scroll">
          {#each groups as [name, rows] (name)}
            <details open={query.trim() !== '' || only || rows.some((r) => r.itemId || r.path === openPath)}>
              <summary>{name} <span class="muted small">{rows.length}</span></summary>
              {#each rows as r (r.path)}
                <button class="file" class:active={r.path === openPath} title={r.path} onclick={() => open(r)} disabled={app.busy || r.state === 'elsewhere'}>
                  <span class="name">{nameIn(r.path)}</span>
                  {#if LABEL[r.state]}<span class="chip" class:accent={r.state === 'edited'} class:warn={r.state === 'changed'}>{LABEL[r.state]}</span>{/if}
                </button>
              {/each}
            </details>
          {:else}
            <p class="muted small">맞는 파일이 없어요.</p>
          {/each}
          {#if list.left.length > 0 && !only}
            <details>
              <summary class="muted">보내지 않은 파일 <span class="small">{list.left.length}</span></summary>
              {#each list.left as l (l.path)}
                <p class="left small" title={l.path}>{l.path}<br /><span class="muted">{WHY[l.reason] ?? '서버 엔진이 보내지 않았어요'}</span></p>
              {/each}
              <p class="muted small">서버 엔진의 설정 파일 편집기에서 고치세요.</p>
            </details>
          {/if}
        </div>
      </div>

      <div class="editor">
        {#if row && saved}
          <div class="head">
            <div class="text">
              <span class="mono path">{row.path}</span>
              <span class="muted small">{formatSize(row.size)}{dirty ? ' · 저장하지 않음' : LABEL[row.state] ? ` · ${LABEL[row.state]}` : ''}</span>
            </div>
            <div class="tabs">
              <button class:on={view === 'edit'} onclick={() => (view = 'edit')}>고치기</button>
              {#if fromServer}<button class:on={view === 'diff'} onclick={() => (view = 'diff')}>서버와 비교</button>{/if}
              <button class:on={view === 'history'} onclick={showHistory}>기록</button>
            </div>
          </div>
          {#if problem}
            <div class="note danger">
              <span class="grow"><button class="link" onclick={() => goTo(problem!.line)}>{problem.line}번째 줄</button>의 문법이 맞지 않아요. 서버가 이 파일을 읽지 못할 수 있어요.<br /><span class="mono small">{problem.message}</span></span>
              <button onclick={() => save(true)} disabled={app.busy}>그래도 저장</button>
            </div>
          {/if}
          {#if view === 'edit'}
            <textarea class="mono" bind:this={area} bind:value={text} oninput={typed} onkeydown={keys} spellcheck="false" wrap="off" aria-label={row.path}></textarea>
          {:else if view === 'diff'}
            <div class="diff mono">
              {#each diff as l}
                <div class={l.kind}>{l.kind === 'gap' ? '⋯' : `${{ add: '+', del: '-', same: ' ' }[l.kind]} ${l.text}`}</div>
              {:else}
                <p class="muted">서버가 보낸 내용과 같아요.</p>
              {/each}
            </div>
            <p class="muted small">− 서버에 있던 줄, + 여기서 고친 줄</p>
          {:else}
            <div class="diff">
              {#each history ?? [] as v, i (`${v.who}${v.commit}`)}
                <div class="version">
                  <span class="grow">{when(v.at)} <span class="chip" class:accent={v.who === 'own'}>{v.who === 'own' ? '여기서 저장' : '서버가 보냄'}</span></span>
                  <button class="ghost" onclick={() => bring(v)} disabled={app.busy} aria-label={`${i + 1}번째 기록 불러오기`}>불러오기</button>
                </div>
              {:else}
                <p class="muted">{history ? '아직 기록이 없어요.' : '기록을 불러오는 중…'}</p>
              {/each}
            </div>
          {/if}
          <div class="foot">
            <button class="primary" onclick={() => save()} disabled={app.busy || (!dirty && row.state !== 'changed')}>{!dirty && row.state === 'changed' ? '내 내용 유지' : '저장'}</button>
            {#if dirty}<button onclick={() => ((text = saved!.text), typed())} disabled={app.busy}>되돌리기</button>{/if}
            {#if row.itemId && fromServer && row.state !== 'applied'}<button onclick={takeServer} disabled={app.busy}>서버 것으로 맞추기</button>{/if}
            {#if row.itemId}<button class="ghost danger" onclick={stop} disabled={app.busy}>그만 보내기</button>{/if}
            <span class="small ok" role="status">{note}</span>
          </div>
        {:else}
          <div class="empty">왼쪽에서 설정 파일을 고르세요.<br />고쳐서 저장해도 게시하기 전에는 서버가 바뀌지 않아요.</div>
        {/if}
      </div>
    </div>
  {/if}
{/if}

<style>
  .bar,
  .foot,
  .head,
  .version {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .bar {
    margin-bottom: 12px;
  }
  .bar select {
    width: auto;
  }
  .gap {
    margin-bottom: 12px;
  }
  .panes {
    display: grid;
    grid-template-columns: minmax(200px, 270px) minmax(0, 1fr);
    gap: 16px;
    height: max(420px, calc(100vh - 290px));
  }
  .files,
  .editor {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-height: 0;
    min-width: 0;
  }
  .scroll {
    overflow: auto;
    flex: 1;
  }
  summary {
    cursor: pointer;
    padding: 5px 2px;
    font-size: 13.5px;
  }
  .file {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    padding: 5px 8px 5px 16px;
    background: transparent;
    text-align: left;
    font-size: 13px;
    border-radius: var(--radius-xs);
  }
  .file:hover:not(:disabled) {
    background: var(--surface-2);
  }
  .file.active {
    background: var(--accent-soft);
  }
  .name {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .file .chip {
    flex: none;
  }
  .left {
    margin: 4px 0 6px 16px;
    overflow-wrap: anywhere;
  }
  .head .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .path {
    font-size: 13px;
    overflow-wrap: anywhere;
  }
  .tabs {
    display: flex;
    gap: 2px;
    flex: none;
  }
  .tabs button {
    background: transparent;
    font-size: 13px;
    padding: 6px 10px;
  }
  .tabs button.on {
    background: var(--surface-3);
  }
  textarea,
  .diff {
    flex: 1;
    min-height: 0;
    font-size: 12.5px;
    line-height: 1.55;
    padding: 10px 12px;
    background: var(--field);
    border: 1px solid var(--field-border);
    border-radius: var(--radius-sm);
  }
  textarea {
    resize: none;
    color: var(--text);
    tab-size: 2;
  }
  .diff {
    overflow: auto;
  }
  .diff.mono div {
    white-space: pre;
    width: max-content;
    min-width: 100%;
  }
  .add {
    background: var(--ok-soft);
  }
  .del {
    background: var(--danger-soft);
  }
  .gap,
  .same {
    color: var(--muted);
  }
  .note.gap {
    color: inherit;
  }
  .note.danger {
    display: flex;
    gap: 10px;
    align-items: center;
  }
  .link {
    background: transparent;
    padding: 0;
    color: inherit;
    text-decoration: underline;
  }
  .foot {
    flex-wrap: wrap;
  }
  .ok {
    color: var(--ok);
  }
  @media (max-width: 760px) {
    .panes {
      grid-template-columns: 1fr;
      height: auto;
    }
    .scroll {
      max-height: 40vh;
    }
    textarea,
    .diff {
      min-height: 50vh;
      flex: none;
    }
  }
</style>
