<script lang="ts">
  // 한국어가 없는 문장을 여러 모드에서 모아 AI와 번역한다 → 한국어 팩으로 나간다
  import { call, saveText } from '../lib/api';
  import type { Scan } from '../lib/preload';
  import { app } from '../lib/state.svelte';

  let { scan, reload }: { scan: Scan; reload: () => Promise<void> } = $props();

  interface Part {
    name: string;
    count: number;
    text: string;
  }
  interface Saved {
    saved: number;
    unchanged: number;
    unknown: number;
    broken: { key: string; source: string; value: string; problem: string }[];
  }
  interface Row {
    key: string;
    source: string;
    existing: string | null;
    value: string | null;
  }

  const p = $derived(app.current!);
  const mods = $derived(scan.jars.filter((j) => j.texts > 0).sort((a, b) => b.missing - a.missing || a.name.localeCompare(b.name)));
  const packable = $derived(['fabric', 'quilt'].includes(p.loader?.type ?? ''));
  const serverTexts = $derived(scan.jars.filter((j) => j.messages.length > 0));
  let picked = $state<Record<string, boolean>>({});
  const chosen = $derived(mods.filter((m) => m.missing && picked[m.id]));
  const lines = $derived(chosen.reduce((n, m) => n + m.missing, 0));
  let parts = $state<Part[]>([]);
  let note = $state('');
  let result = $state<Saved | null>(null);
  let fixes = $state<Record<string, string>>({});
  let input = $state<HTMLInputElement>();

  const PROMPT = [
    '다음은 마인크래프트 모드 여러 개의 영어 문장을 모은 JSON 파일입니다.',
    '값만 자연스러운 한국어로 번역해 주세요.',
    '',
    '지켜 주세요:',
    '- 키는 번역하거나 빼거나 더하지 않습니다.',
    '- 자리표시자와 서식 코드는 글자 하나 바꾸지 않고 개수도 그대로 둡니다. 예: %s %d %1$s %% {0} {player} §a \\n',
    '- %s가 여러 개인데 한국어 어순 때문에 순서가 바뀌면 %1$s, %2$s처럼 번호를 붙입니다.',
    '- 게임 용어는 마인크래프트 한국어판 공식 번역을, 포켓몬 용어는 포켓몬 한국어판 공식 번역을 따릅니다.',
    '- 버튼·메뉴·아이템 이름은 짧게, 안내 문장은 해요체로 씁니다.',
    '- 모드 이름처럼 번역하지 않는 편이 나은 말은 영어 그대로 둡니다.',
    '',
    '돌려주는 방법:',
    '- 받은 파일과 이름이 같은 .json 파일로 만들어 주세요. 파일이 여러 개면 파일마다 하나씩 만듭니다.',
    '- 설명 없이 JSON 전체만 넣고, 중간을 생략하거나 "..."로 줄이지 않습니다.',
    '- 파일을 만들 수 없다면 코드 블록 하나에 JSON 전체만 넣어 주세요.',
  ].join('\n');

  async function gather() {
    result = null;
    const r = await app.run(() => call<Part[]>('preload.batch', { projectId: p.id, jars: chosen.map((m) => m.id) }));
    if (r) parts = r;
    note = '';
  }

  async function copy(text: string, what: string) {
    try {
      await navigator.clipboard.writeText(text);
      note = `${what} 복사했어요. AI 대화창에 붙여 넣으세요.`;
    } catch {
      note = '복사하지 못했어요. 받기를 써 주세요.';
    }
  }

  async function save(name: string, text: string) {
    try {
      const where = await saveText(name, text);
      if (where) note = `저장했어요: ${where}`;
    } catch (e) {
      note = `저장하지 못했어요: ${e instanceof Error ? e.message : String(e)}`;
    }
  }

  function saveAll() {
    const all = Object.assign({}, ...parts.map((x) => JSON.parse(x.text)));
    void save('ko_kr-all.json', JSON.stringify(all, null, 2));
  }

  async function importFiles(files: FileList | null) {
    const list = [...(files ?? [])];
    if (input) input.value = '';
    if (!list.length) return;
    const sum: Saved = { saved: 0, unchanged: 0, unknown: 0, broken: [] };
    const bad: string[] = [];
    for (const f of list) {
      try {
        const r = await call<Saved>('preload.importTexts', { projectId: p.id, text: await f.text() });
        sum.saved += r.saved;
        sum.unchanged += r.unchanged;
        sum.unknown += r.unknown;
        sum.broken.push(...r.broken);
      } catch (e) {
        bad.push(`${f.name}: ${e instanceof Error ? e.message : String(e)}`);
      }
    }
    result = sum;
    fixes = Object.fromEntries(sum.broken.map((b) => [b.key, b.value]));
    note = bad.join(' / ');
    parts = [];
    await reload();
  }

  async function saveFixes() {
    const r = await app.run(() => call<Saved>('preload.saveTexts', { projectId: p.id, strings: fixes }));
    if (!r || !result) return;
    result = { ...result, saved: result.saved + r.saved, broken: r.broken };
    fixes = Object.fromEntries(r.broken.map((b) => [b.key, b.value]));
    await reload();
  }

  // ---- 모드 하나를 줄마다 고치기 ----
  let open = $state('');
  let rows = $state<Row[]>([]);
  let edits = $state<Record<string, string>>({});
  let find = $state('');
  let todo = $state(true);
  const shown = $derived.by(() => {
    const q = find.trim().toLowerCase();
    return rows
      .filter((r) => (!todo || !(r.existing || r.value)) && (!q || `${r.key} ${r.source} ${r.value ?? r.existing ?? ''}`.toLowerCase().includes(q)))
      .slice(0, 100);
  });

  async function openMod(id: string, missing: number) {
    if (open === id) {
      open = '';
      return;
    }
    const r = await app.run(() => call<Row[]>('preload.rows', { projectId: p.id, jar: id }));
    if (!r) return;
    rows = r;
    edits = {};
    todo = missing > 0;
    open = id;
  }

  async function saveRows() {
    const r = await app.run(() => call<Saved>('preload.saveTexts', { projectId: p.id, strings: edits }));
    if (!r) return;
    const broken = new Map(r.broken.map((b) => [b.key, b.problem]));
    note = broken.size ? `자리표시자가 달라 저장하지 않은 줄: ${[...broken].map(([k, w]) => `${k} (${w})`).join(', ')}` : `${r.saved}줄을 저장했어요.`;
    rows = rows.map((x) => (x.key in edits && !broken.has(x.key) ? { ...x, value: edits[x.key].trim() || null } : x));
    edits = Object.fromEntries(Object.entries(edits).filter(([k]) => broken.has(k)));
    await reload();
  }
</script>

{#if !packable}
  <p class="note warn">모아서 번역한 글은 "한국어 팩" 모드로 나가요. 지금은 Fabric·Quilt 서버만 쓸 수 있어요.</p>
{/if}

<div class="item-row">
  <div class="text">
    <span class="title">AI와 한꺼번에 번역</span>
    <span class="desc wrap">① 아래에서 모드 고르기 → ② 모으기 → ③ 안내문과 파일을 AI에 주기 → ④ 돌려받은 파일 올리기. 원본 모드는 바꾸지 않아요.</span>
  </div>
  <button onclick={() => input?.click()} disabled={app.busy || !packable}>번역 파일 올리기</button>
  <input bind:this={input} type="file" accept=".json,.txt" multiple hidden onchange={(e) => importFiles(e.currentTarget.files)} />
  <button class="primary" onclick={gather} disabled={!chosen.length || app.busy || !packable}>{chosen.length ? `${lines.toLocaleString()}줄 모으기` : '모으기'}</button>
</div>

{#if parts.length}
  <div class="group parts">
    <div class="item-row slim">
      <div class="text"><span class="title">{parts.length > 1 ? `파일 ${parts.length}개로 나눴어요` : '파일 하나예요'}</span><span class="desc wrap">긴 파일은 AI가 중간을 빼먹기 쉬워 나눴어요. 파일을 다루는 AI(Claude Code 등)에는 한 파일로 줘도 돼요.</span></div>
      <button onclick={() => copy(PROMPT, '안내문을')}>안내문 복사</button>
      <button onclick={saveAll}>한 파일로 받기</button>
    </div>
    {#each parts as x (x.name)}
      <div class="item-row slim">
        <div class="text"><span class="title mono">{x.name}</span><span class="desc">{x.count.toLocaleString()}줄</span></div>
        <button onclick={() => copy(`${PROMPT}\n\n----- ${x.name} -----\n${x.text}`, `${x.name}을(를) 안내문과 함께`)}>안내문+내용 복사</button>
        <button onclick={() => save(x.name, x.text)}>받기</button>
      </div>
    {/each}
  </div>
{/if}

{#if note}<p class="note">{note}</p>{/if}
{#if result}
  <p class="note ok">{result.saved.toLocaleString()}줄을 저장했어요.{#if result.unchanged} 영어 그대로인 {result.unchanged}줄은 두었어요.{/if}{#if result.unknown} 이 서버의 모드에 없는 {result.unknown}줄은 넘겼어요.{/if}</p>
  {#if result.broken.length}
    <div class="group">
      <div class="item-row slim">
        <div class="text"><span class="title">자리표시자가 달라 저장하지 않은 {result.broken.length}줄</span><span class="desc wrap">그대로 쓰면 게임에서 글자가 깨져요. 고친 뒤 저장하세요.</span></div>
        <button class="primary" onclick={saveFixes} disabled={app.busy}>고친 것 저장</button>
      </div>
      {#each result.broken.slice(0, 100) as b (b.key)}
        <div class="item-row slim">
          <div class="text"><span class="desc wrap">{b.source}</span><span class="desc mono">{b.problem}</span></div>
          <input class="long" bind:value={fixes[b.key]} />
        </div>
      {/each}
    </div>
  {/if}
{/if}

<div class="section-title">
  모드 <span class="chip">{mods.length}</span>
  <span class="grow"></span>
  <button class="ghost" onclick={() => (picked = Object.fromEntries(mods.filter((m) => m.missing).map((m) => [m.id, true])))}>모두 고르기</button>
  <button class="ghost" onclick={() => (picked = {})} disabled={!chosen.length}>고르기 취소</button>
</div>
<div class="group">
  {#each mods as m (m.id)}
    <div class="item-row slim">
      <input type="checkbox" checked={!!picked[m.id]} disabled={!m.missing} onchange={(e) => (picked[m.id] = e.currentTarget.checked)} aria-label={m.name} />
      <div class="text"><span class="title">{m.name}</span></div>
      {#if m.missing}<span class="chip warn">{m.missing.toLocaleString()} / {m.texts.toLocaleString()}줄 남음</span>{:else}<span class="chip accent">한국어 있음</span>{/if}
      <button class="ghost" onclick={() => openMod(m.id, m.missing)} disabled={app.busy}>{open === m.id ? '접기' : '줄 보기'}</button>
    </div>
    {#if open === m.id}
      <div class="lines">
        <div class="row">
          <input class="grow" placeholder="찾기" bind:value={find} />
          <label class="row small muted"><input type="checkbox" bind:checked={todo} /> 한국어가 없는 줄만</label>
          <button class="primary" onclick={saveRows} disabled={!Object.keys(edits).length || app.busy || !packable}>저장</button>
        </div>
        {#each shown as r (r.key)}
          <div class="line">
            <span class="small" title={r.key}>{r.source}</span>
            <input value={edits[r.key] ?? r.value ?? ''} placeholder={r.existing ?? '한국어'} oninput={(e) => (edits[r.key] = e.currentTarget.value)} />
          </div>
        {/each}
        {#if shown.length === 100}<p class="muted small">100줄까지 보여요. 찾기로 좁혀 보세요.</p>{/if}
      </div>
    {/if}
  {/each}
</div>

{#if serverTexts.length}
  <div class="section-title">플러그인 메시지 파일 <span class="chip">{serverTexts.length}</span></div>
  <div class="group">
    {#each serverTexts as j (j.id)}
      <div class="item-row slim">
        <div class="text"><span class="title">{j.name}</span><span class="desc mono">{j.messages.join(', ')}</span></div>
        {#if j.item}<button onclick={() => (app.tab = 'l10n')}>한글화 탭에서</button>{/if}
      </div>
    {/each}
  </div>
{/if}

<style>
  .wrap {
    white-space: normal;
  }
  .parts {
    margin-top: 6px;
  }
  .slim {
    min-height: 46px;
    padding-top: 7px;
    padding-bottom: 7px;
  }
  .item-row .long {
    width: 46%;
  }
  .lines {
    padding: 10px 16px 14px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    border-top: 1px solid var(--separator);
  }
  .line {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
    align-items: center;
  }
  .line span {
    overflow-wrap: anywhere;
  }
</style>
