<script lang="ts">
  import { call, CLIENT, formatSize, modLoaderOf, openUrl, targetName, type Item, type Project, type VersionChoice } from '../lib/api';
  import { app } from '../lib/state.svelte';
  import DotMods from './DotMods.svelte';
  import EssentialsPanel from './EssentialsPanel.svelte';
  import ModpackPanel from './ModpackPanel.svelte';
  import ModpackPicker from './ModpackPicker.svelte';
  import ModrinthBrowser from './ModrinthBrowser.svelte';
  import RecommendedMods from './RecommendedMods.svelte';

  const p = $derived(app.current!);

  let browsing = $state(false);
  let recommending = $state(false);
  let official = $state(false);
  // ---- 모드팩 ----
  let packing = $state(false);
  // 모드팩은 같은 로더의 모드 서버에만 넣는다
  const takesPack = $derived(p.targets.some((t) => modLoaderOf(t.software.name)));
  async function putPack(modrinthId: string, versionId: string) {
    const r = await call<{ project: Project }>('modpack.put', { projectId: p.id, modrinthId, versionId });
    app.replace(r.project);
    packing = false;
    check();
  }
  let messages = $state<{ tone: 'ok' | 'warn'; text: string }[]>([]);

  interface Changed {
    project: Project;
    added?: { name: string; dependency: boolean }[];
    skipped?: { name: string; reason: string }[];
    conflicts?: { name: string; with: string }[];
    problems?: { name: string; reason: string }[];
  }
  /** 고친 결과를 화면에 반영하고, 함께 들어간 것·경고를 알린다 */
  function changed(r: Changed | undefined) {
    if (!r) return;
    app.replace(r.project);
    messages = [];
    const names = (r.added ?? []).map((a) => a.name);
    if (names.length) messages.push({ tone: 'ok', text: `필요해서 함께 넣었어요: ${names.join(', ')}` });
    for (const s of [...(r.skipped ?? []), ...(r.problems ?? [])]) messages.push({ tone: 'warn', text: `${s.name}: ${s.reason}` });
    for (const c of r.conflicts ?? []) messages.push({ tone: 'warn', text: `${c.name}은(는) ${c.with}와(과) 함께 쓸 수 없다고 해요.` });
    check();
  }

  // ---- 검사: 의존성·게임 버전·로더·충돌 ----
  type Fix =
    | { kind: 'addDependency'; projectId: string; versionId?: string }
    | { kind: 'compatible'; itemId: string; target: string }
    | { kind: 'packBoth'; projectId: string }
    | { kind: 'remove'; itemId: string };
  interface Issue {
    level: 'error' | 'warn';
    itemId: string;
    itemName: string;
    target?: string;
    message: string;
    other?: string;
    fix?: Fix;
  }
  let issues = $state<Issue[]>([]);
  let otherNames = $state<Record<string, string>>({});
  let checking = $state(false);
  let showIssues = $state(true);

  async function check() {
    const id = p.id;
    checking = true;
    try {
      await app.settled();
      const edits = app.edits;
      const r = await call<{ project: Project; issues: Issue[]; offline: boolean }>('compat.check', { projectId: id });
      if (app.current?.id !== id) return;
      issues = r.issues;
      // 확인하는 사이에 고쳤으면 화면의 것이 더 새것이다
      if (app.edits === edits && JSON.stringify(r.project) !== JSON.stringify($state.snapshot(p))) app.replace(r.project);
      const unknown = [...new Set(r.issues.map((i) => i.other).filter((x): x is string => !!x && !otherNames[x]))];
      if (unknown.length) {
        const list = await call<{ id: string; title: string }[]>('modrinth.projects', { ids: unknown });
        otherNames = { ...otherNames, ...Object.fromEntries(list.map((x) => [x.id, x.title])) };
      }
    } catch {
      // 인터넷이 없어도 목록은 그대로 쓴다
    } finally {
      checking = false;
    }
  }
  $effect(() => {
    void p.id;
    void p.minecraft;
    check();
  });

  async function fix(fixes: Fix[]) {
    changed(await app.run(() => call<Changed>('compat.fix', { projectId: p.id, fixes })));
  }
  const fixLabel = (f: Fix) => (f.kind === 'addDependency' ? '넣기' : f.kind === 'compatible' ? '맞는 판으로' : f.kind === 'packBoth' ? '양쪽에 넣기' : '빼기');
  const issueText = (i: Issue) =>
    i.other && i.message.includes('빠졌어요') ? `${otherNames[i.other] ?? i.other}이(가) 필요해요` : i.message;
  const errors = $derived(issues.filter((i) => i.level === 'error'));
  const fixable = $derived(issues.filter((i) => i.fix && i.fix.kind !== 'remove').map((i) => i.fix!));

  // ---- 업데이트 ----
  interface Update {
    itemId: string;
    name: string;
    target: string;
    from: string;
    to: { id: string; versionNumber: string; versionType: string };
  }
  let updates = $state<Update[] | null>(null);
  async function checkUpdates() {
    const r = await app.run(() => call<Update[]>('items.checkUpdates', { projectId: p.id }));
    if (r) updates = r;
  }
  async function applyUpdates(list: Update[]) {
    const r = await app.run(() =>
      call<Changed>('items.applyUpdates', {
        projectId: p.id,
        updates: list.map((u) => ({ itemId: u.itemId, target: u.target, versionId: u.to.id })),
      }),
    );
    if (r) {
      changed(r);
      updates = (updates ?? []).filter((u) => !list.includes(u));
    }
  }
  const updatesOf = (item: Item) => (updates ?? []).filter((u) => u.itemId === item.id);

  // ---- 펼치기 ----
  let open = $state<string | null>(null);
  function toggle(id: string) {
    open = open === id ? null : id;
    picking = null;
  }

  // ---- 버전 고르기 ----
  let picking = $state<{ item: string; target: string } | null>(null);
  let choices = $state<VersionChoice[]>([]);
  let loadingChoices = $state(false);

  async function openPicker(item: Item, target: string) {
    if (item.source.provider !== 'modrinth') return;
    if (picking?.item === item.id && picking.target === target) {
      picking = null;
      return;
    }
    picking = { item: item.id, target };
    choices = [];
    loadingChoices = true;
    const modrinthId = item.source.projectId;
    const r = await app.run(() => call<VersionChoice[]>('modrinth.versions', { projectId: p.id, modrinthId, target }));
    loadingChoices = false;
    choices = r ?? [];
  }

  async function choose(v: VersionChoice) {
    if (!picking) return;
    const { item, target } = picking;
    const r = await app.run(() =>
      call<Changed>('items.setVersion', { projectId: p.id, itemId: item, target, versionId: v.id }),
    );
    if (r) {
      changed(r);
      picking = null;
      updates = updates?.filter((u) => !(u.itemId === item && u.target === target)) ?? null;
    }
  }

  // ---- 고치기 (저장) ----
  function edit(f: (draft: Project) => void) {
    const draft = $state.snapshot(p) as Project;
    f(draft);
    app.save(draft);
  }

  function setGroup(item: Item, index: number, value: string) {
    edit((d) => {
      d.items.find((x) => x.id === item.id)!.placements[index].group = value || undefined;
    });
  }

  function dropPlacement(item: Item, index: number) {
    edit((d) => {
      d.items.find((x) => x.id === item.id)!.placements.splice(index, 1);
    });
  }

  async function removeItem(item: Item) {
    const r = await app.run(() => call<Project>('items.remove', { projectId: p.id, itemId: item.id }));
    if (r) {
      app.replace(r);
      check();
    }
  }

  const modrinthItems = $derived(p.items.filter((i) => i.source.provider === 'modrinth'));
  // "내 파일 넣기"로 넣은 jar (files/jars/)
  const hasWork = $derived(!!app.dist?.work);
  async function setPrivate(item: Item, box: HTMLInputElement) {
    const want = box.checked;
    const r = await app.run(() => call<Project>('items.setPrivate', { projectId: p.id, itemId: item.id, private: want }));
    if (r) app.replace(r);
    else box.checked = !want;
  }
  const isOwnJar = (i: Item) => i.source.provider === 'local' && i.source.path.startsWith('jars/');
  const isDot = (i: Item) => i.source.provider === 'dot';
  const listed = $derived(p.items.filter((i) => i.source.provider !== 'local' || isOwnJar(i)));

  // ---- 내 파일 넣기: 직접 받은 모드·플러그인 jar ----
  let picker = $state<HTMLInputElement | null>(null);
  let dragging = $state(false);
  let adding = $state(false);

  /** 파일을 base64로 (큰 파일도 한 번에: data URL에서 앞부분을 뗀다) */
  function base64Of(file: File): Promise<string> {
    return new Promise((resolve, reject) => {
      const r = new FileReader();
      r.onload = () => resolve(String(r.result).split(',', 2)[1] ?? '');
      r.onerror = () => reject(r.error);
      r.readAsDataURL(file);
    });
  }

  interface AddedJar {
    project: Project;
    name: string;
    version: string | null;
    targets: string[];
    replaced: { from: string | null } | null;
  }

  async function addFiles(files: FileList | File[] | null | undefined) {
    const list = [...(files ?? [])];
    if (!list.length) return;
    adding = true;
    messages = [];
    try {
      for (const f of list) {
        if (!f.name.toLowerCase().endsWith('.jar')) {
          messages.push({ tone: 'warn', text: `${f.name}: jar 파일만 넣을 수 있어요. 다른 파일은 파일 탭에서 넣어요.` });
          continue;
        }
        try {
          const r = await call<AddedJar>('items.addJar', { projectId: p.id, fileName: f.name, base64: await base64Of(f) });
          app.replace(r.project);
          const where = r.targets.map((t) => targetName(p, t)).join(' · ');
          const ver = r.version ? ` ${r.version}` : '';
          messages.push({
            tone: 'ok',
            text: r.replaced
              ? `새 판으로 바꿨어요: ${r.name} ${r.replaced.from ?? '?'} → ${r.version ?? '?'} (${where})`
              : `넣었어요: ${r.name}${ver} → ${where}`,
          });
        } catch (e) {
          messages.push({ tone: 'warn', text: e instanceof Error ? e.message : String(e) });
        }
      }
    } finally {
      adding = false;
      if (picker) picker.value = '';
      check();
    }
  }
  const allTargets = $derived([CLIENT, ...p.targets.map((t) => t.id)]);
  const missingTargets = (item: Item) => allTargets.filter((t) => !item.placements.some((x) => x.target === t));
  const pageUrl = (item: Item) =>
    item.source.provider === 'modrinth' ? `https://modrinth.com/${item.source.projectType}/${item.source.slug}` : 'https://github.com/Doteuu-Graphics/Dot_Plugins';
  const pickingNew = (item: Item) =>
    picking !== null && picking.item === item.id && !item.placements.some((x) => x.target === picking!.target);

  /** 한 줄 요약: 어디에 들어가는지 */
  function where(item: Item): string {
    const client = item.placements.some((x) => x.target === CLIENT);
    const servers = item.placements.filter((x) => x.target !== CLIENT).map((x) => targetName(p, x.target));
    const parts = [];
    if (client) parts.push('클라이언트');
    if (servers.length > 2) parts.push(`서버 ${servers.length}곳`);
    else parts.push(...servers);
    return parts.join(' · ');
  }
  const version = (item: Item) =>
    item.source.provider === 'local' ? (item.source.version ?? '') : (item.placements[0]?.file?.versionNumber ?? '');
</script>

{#snippet versionList(currentId: string | undefined, targetLabel: string)}
  <div class="picker">
    {#if loadingChoices}<div class="muted small">불러오는 중…</div>{/if}
    {#each choices as v (v.id)}
      <button class="choice" class:current={v.id === currentId} onclick={() => choose(v)}>
        <span class="mono grow">{v.versionNumber}</span>
        {#if v.versionType !== 'release'}<span class="chip warn">{v.versionType}</span>{/if}
        <span class="muted small">{v.datePublished.slice(0, 10)}</span>
      </button>
    {:else}
      {#if !loadingChoices}<div class="muted small">{targetLabel}에 맞는 버전이 없어요.</div>{/if}
    {/each}
  </div>
{/snippet}

{#if browsing}
  <ModrinthBrowser onclose={() => {
    browsing = false;
    check();
  }} />
{:else if recommending}
  <RecommendedMods
    ondone={(list) => {
      recommending = false;
      messages = list;
      check();
    }}
    onclose={() => (recommending = false)}
  />
{:else if official}
  <DotMods
    ondone={(list) => {
      official = false;
      messages = list;
      check();
    }}
    onclose={() => (official = false)}
  />
{:else if packing}
  <ModpackPicker
    fixed={p.modpack ? { id: p.modpack.projectId, title: p.modpack.name } : null}
    current={p.modpack?.versionId}
    action={p.modpack ? '이 버전으로 바꾸기' : '이 서버에 넣기'}
    onpick={putPack}
    onclose={() => (packing = false)}
  >
    {#snippet children(s)}
      {#if s.minecraft !== p.minecraft || s.loader.version !== p.loader?.version}
        <div class="note warn">이 서버의 게임·모드 로더 버전도 {s.minecraft} · {s.loader.type} {s.loader.version}(으)로 바뀌어요.</div>
      {/if}
    {/snippet}
  </ModpackPicker>
{:else}
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="drop"
  class:dragging
  ondragover={(e) => {
    if (e.dataTransfer?.types.includes('Files')) {
      e.preventDefault();
      dragging = true;
    }
  }}
  ondragleave={() => (dragging = false)}
  ondrop={(e) => {
    e.preventDefault();
    dragging = false;
    addFiles(e.dataTransfer?.files);
  }}
>
{#if dragging}<div class="drop-hint">여기에 놓으면 jar를 넣어요</div>{/if}
<div class="toolbar">
  <button class="primary" onclick={() => (browsing = true)}>Modrinth에서 찾아 넣기</button>
  <button
    title="직접 받은 모드·플러그인 jar를 넣어요. 끌어다 놓아도 돼요. 클라이언트·서버 중 어디에 둘지는 jar 안의 정보로 정해요."
    onclick={() => picker?.click()}
    disabled={adding || app.busy}>{adding ? '넣는 중…' : '내 파일 넣기'}</button
  >
  <button title="도트 챗처럼 Doteuu가 직접 만든 모드·플러그인이에요." onclick={() => (official = true)} disabled={app.busy}>도트 모드</button>
  {#if takesPack}<button onclick={() => (recommending = true)} disabled={app.busy}>추천 모드</button>{/if}
  {#if takesPack && !p.modpack}<button onclick={() => (packing = true)} disabled={app.busy}>모드팩 넣기</button>{/if}
  <input bind:this={picker} type="file" accept=".jar" multiple hidden onchange={(e) => addFiles(e.currentTarget.files)} />
  <span class="grow"></span>
  <button class="ghost" onclick={checkUpdates} disabled={app.busy}>업데이트 확인</button>
  <button class="ghost" onclick={check} disabled={checking}>{checking ? '검사 중…' : '다시 검사'}</button>
</div>

{#each messages as m}<div class="note {m.tone} msg">{m.text}</div>{/each}

<EssentialsPanel
  ondone={(list) => {
    messages = list;
    check();
  }}
/>

{#if p.modpack}<ModpackPanel onchangeversion={() => (packing = true)} onchanged={check} />{/if}

{#if issues.length}
  <div class="section-title">
    <span class="grow">검사 <span class="count">{errors.length ? `문제 ${errors.length}` : ''}{errors.length && issues.length > errors.length ? ' · ' : ''}{issues.length > errors.length ? `확인 ${issues.length - errors.length}` : ''}</span></span>
    {#if fixable.length > 1}<button class="ghost" onclick={() => fix(fixable)} disabled={app.busy}>고칠 수 있는 것 모두 고치기</button>{/if}
    <button class="ghost" onclick={() => (showIssues = !showIssues)}>{showIssues ? '접기' : '펼치기'}</button>
  </div>
  {#if showIssues}
    <div class="rows">
      {#each issues as i (i.itemId + i.message + (i.other ?? '') + (i.target ?? ''))}
        <div class="item-row issue">
          <span class="chip" class:danger={i.level === 'error'} class:warn={i.level === 'warn'}>{i.level === 'error' ? '문제' : '확인'}</span>
          <div class="text">
            <span class="title">{i.itemName}{i.target ? ` · ${targetName(p, i.target)}` : ''}</span>
            <span class="desc">{issueText(i)}</span>
          </div>
          {#if i.fix}<button class:primary={i.level === 'error'} onclick={() => fix([i.fix!])} disabled={app.busy}>{fixLabel(i.fix)}</button>{/if}
        </div>
      {/each}
    </div>
  {/if}
{/if}

{#if updates}
  <div class="section-title">
    <span class="grow">업데이트 <span class="count">{updates.length}</span></span>
    {#if updates.length > 1}<button class="ghost" onclick={() => applyUpdates(updates!)} disabled={app.busy}>모두 업데이트</button>{/if}
    <button class="ghost" onclick={() => (updates = null)}>닫기</button>
  </div>
  <div class="rows">
    {#each updates as u (u.itemId + u.target)}
      <div class="item-row">
        <div class="text">
          <span class="title">{u.name} · {targetName(p, u.target)}</span>
          <span class="desc mono">{u.from} → {u.to.versionNumber}{u.to.versionType !== 'release' ? ` (${u.to.versionType})` : ''}</span>
        </div>
        <button class="primary" onclick={() => applyUpdates([u])} disabled={app.busy}>업데이트</button>
      </div>
    {:else}
      <div class="empty">모두 최신이에요.</div>
    {/each}
  </div>
{/if}

<div class="section-title">{p.modpack ? '직접 넣은 것' : '들어 있는 것'} <span class="count">{listed.length}</span></div>
<div class="rows">
  {#each listed as item (item.id)}
    {@const notes = item.notes ?? []}
    <div class="item" class:open={open === item.id}>
      <div class="item-row head" role="button" tabindex="0" onclick={() => toggle(item.id)} onkeydown={(e) => e.key === 'Enter' && toggle(item.id)}>
        <div class="text">
          <span class="title">{item.name}</span>
          <span class="desc">{where(item)}</span>
        </div>
        {#if isOwnJar(item)}<span class="chip" title="직접 넣은 파일">내 파일</span>{/if}
        {#if isDot(item)}<span class="chip" title="Doteuu가 만든 모드">도트 모드</span>{/if}
        {#if item.private}<span class="chip accent" title="공개 저장소에 올리지 않아요">비공개</span>{/if}
        {#if notes.length}<span class="chip warn" title={notes.join('\n')}>주의 {notes.length}</span>{/if}
        {#if updatesOf(item).length}<span class="chip accent" title="업데이트가 있어요">{updatesOf(item)[0].from} → {updatesOf(item)[0].to.versionNumber}</span>{/if}
        <span class="mono muted ver-sum">{version(item)}</span>
        <svg class="chev" viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="m6 9 6 6 6-6" /></svg>
      </div>

      {#if open === item.id}
        <div class="detail">
          {#each notes as n}<div class="note warn">{n}</div>{/each}
          {#each item.placements as pl, i (pl.target)}
            <div class="place">
              <span class="chip" class:accent={pl.target === CLIENT} title={pl.path}>{targetName(p, pl.target)}</span>
              {#if isOwnJar(item)}
                <span class="mono muted small" title="놓을 곳">{pl.path}</span>
              {:else if isDot(item)}
                <span class="mono muted small" title={pl.path}>{pl.file?.versionNumber} · {formatSize(pl.file?.size ?? 0)}</span>
              {:else}
                <button class="ghost ver" title="버전 바꾸기" onclick={() => openPicker(item, pl.target)}>
                  {pl.file?.versionNumber} <span class="muted">· {formatSize(pl.file?.size ?? 0)} ▾</span>
                </button>
              {/if}
              <span class="grow"></span>
              {#if pl.target === CLIENT}
                <select value={pl.group ?? ''} onchange={(e) => setGroup(item, i, e.currentTarget.value)}>
                  <option value="">필수</option>
                  {#each p.groups as g}<option value={g.id}>선택: {g.name}</option>{/each}
                </select>
              {/if}
              <button class="icon-btn danger" title="여기서 빼기" onclick={() => dropPlacement(item, i)} disabled={item.placements.length <= 1}>
                <svg viewBox="0 0 12 12" width="11" height="11"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7" stroke="currentColor" stroke-width="1.4" /></svg>
              </button>
            </div>
            {#if picking?.item === item.id && picking.target === pl.target}
              {@render versionList(pl.file?.versionId, targetName(p, pl.target))}
            {/if}
          {/each}
          {#if pickingNew(item)}
            {@render versionList(undefined, targetName(p, picking!.target))}
          {/if}
          <div class="row foot">
            {#if isOwnJar(item)}
              <span class="muted small">새 판은 그 jar를 다시 넣으면 바뀌어요.</span>
              {#if item.private || (hasWork && !item.placements.some((x) => x.target === CLIENT))}
                <label class="private" title="유료 플러그인처럼 나눠 주면 안 되는 파일이에요. 비공개 작업 저장소에만 두고, 서버 엔진이 토큰으로 받아요.">
                  <input type="checkbox" checked={item.private ?? false} disabled={app.busy} onchange={(e) => setPrivate(item, e.currentTarget)} />
                  공개 저장소에 올리지 않기
                </label>
              {/if}
            {:else if isDot(item)}
              <span class="muted small">새 판은 위의 업데이트 확인으로 바꿔요. 뺀 곳에 다시 넣으려면 모두 빼고 다시 넣으세요.</span>
            {:else}
              {#each missingTargets(item) as t}
                <button class="ghost" onclick={() => openPicker(item, t)}>+ {targetName(p, t)}</button>
              {/each}
            {/if}
            <span class="grow"></span>
            {#if !isOwnJar(item)}<button class="ghost" onclick={() => openUrl(pageUrl(item))}>{isDot(item) ? 'GitHub' : 'Modrinth'}</button>{/if}
            <button class="ghost danger" onclick={() => removeItem(item)}>모두 빼기</button>
          </div>
        </div>
      {/if}
    </div>
  {:else}
    <div class="empty">아직 아무것도 없어요. 위에서 찾아 넣거나, 직접 받은 jar를 여기에 끌어다 놓으세요.</div>
  {/each}
</div>
</div>
{/if}

<style>
  .private {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
    cursor: pointer;
  }
  .drop {
    position: relative;
  }
  .drop.dragging {
    outline: 2px dashed var(--accent);
    outline-offset: 6px;
    border-radius: var(--radius-sm);
  }
  .drop-hint {
    position: sticky;
    top: 0;
    z-index: 5;
    margin-bottom: 8px;
    padding: 10px 14px;
    border-radius: var(--radius-sm);
    background: var(--accent-soft);
    color: var(--accent-ink);
    text-align: center;
  }
  .toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }
  .toolbar button {
    white-space: nowrap;
  }
  .issue .chip {
    width: 42px;
    justify-content: center;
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
  .msg {
    margin-top: 10px;
  }
  .count {
    font-weight: 500;
    opacity: 0.8;
  }
  .icon {
    width: 36px;
    height: 36px;
    border-radius: 10px;
    flex: none;
    background: var(--surface-3);
    object-fit: cover;
  }
  .item {
    border-radius: 14px;
  }
  .head {
    cursor: pointer;
    user-select: none;
    transition: background 0.12s;
  }
  .head:hover {
    background: var(--surface-2);
  }
  .item.open .head {
    border-bottom-left-radius: 0;
    border-bottom-right-radius: 0;
  }
  .ver-sum {
    font-size: 12px;
    max-width: 180px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .chev {
    color: var(--muted);
    flex: none;
    transition: transform 0.15s;
  }
  .item.open .chev {
    transform: rotate(180deg);
  }
  .detail {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 10px 12px 10px 16px;
    background: var(--surface);
    border: 1px solid var(--glass-border);
    border-top: none;
    border-radius: 0 0 14px 14px;
  }
  .place {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .place .chip {
    width: 78px;
    justify-content: center;
  }
  .ver {
    font-family: var(--mono);
    font-size: 12.5px;
    color: var(--text);
    white-space: nowrap;
  }
  .foot {
    flex-wrap: wrap;
    gap: 4px;
    padding-top: 4px;
  }
  .picker {
    display: flex;
    flex-direction: column;
    gap: 2px;
    max-height: 240px;
    overflow-y: auto;
    padding: 6px;
    border-radius: var(--radius-sm);
    background: var(--field);
  }
  .choice {
    display: flex;
    gap: 10px;
    align-items: center;
    text-align: left;
    background: transparent;
    padding: 5px 8px;
  }
  .choice.current {
    background: var(--accent-soft);
  }
</style>
