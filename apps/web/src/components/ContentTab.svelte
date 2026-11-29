<script lang="ts">
  import { call, CLIENT, formatSize, openUrl, targetName, type Item, type Project, type SearchHit, type VersionChoice } from '../lib/api';
  import { app } from '../lib/state.svelte';

  const p = $derived(app.current!);

  // ---- 검색 ----
  type Kind = 'mod' | 'plugin' | 'resourcepack' | 'shader';
  const KINDS: { id: Kind; label: string }[] = [
    { id: 'mod', label: '모드' },
    { id: 'plugin', label: '플러그인' },
    { id: 'resourcepack', label: '리소스팩' },
    { id: 'shader', label: '쉐이더' },
  ];
  let kind = $state<Kind>('mod');
  let query = $state('');
  let hits = $state<SearchHit[]>([]);
  let total = $state(0);
  let searched = $state(false);
  let messages = $state<{ tone: 'ok' | 'warn'; text: string }[]>([]);

  async function search() {
    const r = await app.run(() =>
      call<{ hits: SearchHit[]; total_hits: number }>('modrinth.search', { projectId: p.id, query, kind }),
    );
    if (r) {
      hits = r.hits;
      total = r.total_hits;
      searched = true;
    }
  }

  const inProject = (id: string) => p.items.some((i) => i.source.provider === 'modrinth' && i.source.projectId === id);

  interface AddResult {
    project: Project;
    added: { name: string; notes: string[]; dependency: boolean }[];
    skipped: { name: string; reason: string }[];
  }

  async function add(hit: SearchHit) {
    messages = [];
    const r = await app.run(() => call<AddResult>('items.addModrinth', { projectId: p.id, modrinthId: hit.project_id }));
    if (!r) return;
    app.replace(r.project);
    const names = r.added.map((a) => a.name + (a.dependency ? '(필요해서 함께)' : ''));
    if (names.length) messages.push({ tone: 'ok', text: `${names.join(', ')}을(를) 넣었어요.` });
    for (const s of r.skipped) messages.push({ tone: 'warn', text: `${s.name}: ${s.reason}` });
  }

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
      call<Project>('items.setVersion', { projectId: p.id, itemId: item, target, versionId: v.id }),
    );
    if (r) {
      app.replace(r);
      picking = null;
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
    if (r) app.replace(r);
  }

  const modrinthItems = $derived(p.items.filter((i) => i.source.provider === 'modrinth'));
  const allTargets = $derived([CLIENT, ...p.targets.map((t) => t.id)]);
  const missingTargets = (item: Item) => allTargets.filter((t) => !item.placements.some((x) => x.target === t));
  const pageUrl = (item: Item) =>
    item.source.provider === 'modrinth' ? `https://modrinth.com/${item.source.projectType}/${item.source.slug}` : '';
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
  const version = (item: Item) => item.placements[0]?.file?.versionNumber ?? '';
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

<div class="searchbar glass">
  <div class="kinds">
    {#each KINDS as k}
      <button class="kind" class:active={kind === k.id} onclick={() => (kind = k.id)}>{k.label}</button>
    {/each}
  </div>
  <input
    class="grow"
    bind:value={query}
    placeholder="Modrinth에서 찾기"
    title={`${p.minecraft}${p.loader ? ` · ${p.loader.type}` : ''}에 맞는 것만 보여요. 넣으면 클라이언트·서버 중 들어갈 곳을 자동으로 정해요.`}
    onkeydown={(e) => e.key === 'Enter' && search()}
  />
  <button class="primary" onclick={search} disabled={app.busy}>찾기</button>
</div>

{#each messages as m}<div class="note {m.tone} msg">{m.text}</div>{/each}

{#if searched}
  <div class="section-title">
    <span class="grow">검색 결과</span>
    {#if total > hits.length}<span>{hits.length} / {total.toLocaleString()}</span>{/if}
    <button class="ghost" onclick={() => (searched = false)}>닫기</button>
  </div>
  <div class="rows">
    {#each hits as h (h.project_id)}
      <div class="item-row">
        {#if h.icon_url}<img class="icon" src={h.icon_url} alt="" />{:else}<div class="icon"></div>{/if}
        <div class="text">
          <span class="title">{h.title}</span>
          <span class="desc">{h.description}</span>
        </div>
        <button class:primary={!inProject(h.project_id)} onclick={() => add(h)} disabled={app.busy || inProject(h.project_id)}>
          {inProject(h.project_id) ? '들어 있음' : '넣기'}
        </button>
      </div>
    {:else}
      <div class="empty">찾은 것이 없어요.</div>
    {/each}
  </div>
{/if}

<div class="section-title">들어 있는 것 <span class="count">{modrinthItems.length}</span></div>
<div class="rows">
  {#each modrinthItems as item (item.id)}
    {@const notes = item.notes ?? []}
    <div class="item" class:open={open === item.id}>
      <div class="item-row head" role="button" tabindex="0" onclick={() => toggle(item.id)} onkeydown={(e) => e.key === 'Enter' && toggle(item.id)}>
        <div class="text">
          <span class="title">{item.name}</span>
          <span class="desc">{where(item)}</span>
        </div>
        {#if notes.length}<span class="chip warn" title={notes.join('\n')}>주의 {notes.length}</span>{/if}
        <span class="mono muted ver-sum">{version(item)}</span>
        <svg class="chev" viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="m6 9 6 6 6-6" /></svg>
      </div>

      {#if open === item.id}
        <div class="detail">
          {#each notes as n}<div class="note warn">{n}</div>{/each}
          {#each item.placements as pl, i (pl.target)}
            <div class="place">
              <span class="chip" class:accent={pl.target === CLIENT} title={pl.path}>{targetName(p, pl.target)}</span>
              <button class="ghost ver" title="버전 바꾸기" onclick={() => openPicker(item, pl.target)}>
                {pl.file?.versionNumber} <span class="muted">· {formatSize(pl.file?.size ?? 0)} ▾</span>
              </button>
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
            {#each missingTargets(item) as t}
              <button class="ghost" onclick={() => openPicker(item, t)}>+ {targetName(p, t)}</button>
            {/each}
            <span class="grow"></span>
            <button class="ghost" onclick={() => openUrl(pageUrl(item))}>Modrinth</button>
            <button class="ghost danger" onclick={() => removeItem(item)}>모두 빼기</button>
          </div>
        </div>
      {/if}
    </div>
  {:else}
    <div class="empty">아직 아무것도 없어요. 위에서 찾아 넣으세요.</div>
  {/each}
</div>

<style>
  .searchbar {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px;
    border-radius: 16px;
  }
  .searchbar input {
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
