<script lang="ts">
  import { call, CLIENT, formatSize, openUrl, targetName, type Item, type Project, type SearchHit, type VersionChoice } from '../lib/api';
  import { app } from '../lib/state.svelte';

  const p = $derived(app.current!);

  // ---- 검색 ----
  type Kind = 'mod' | 'plugin' | 'resourcepack' | 'shader';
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
    for (const a of r.added) {
      messages.push({ tone: 'ok', text: `${a.name}${a.dependency ? ' (필요한 모드라 함께)' : ''}을(를) 넣었어요.` });
      for (const n of a.notes) messages.push({ tone: 'warn', text: `${a.name}: ${n}` });
    }
    for (const s of r.skipped) messages.push({ tone: 'warn', text: `${s.name}은(는) 넣지 못했어요: ${s.reason}` });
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
</script>

{#snippet versionList(currentId: string | undefined, targetLabel: string)}
  <div class="picker">
    {#if loadingChoices}<div class="muted small">버전 목록을 받는 중…</div>{/if}
    {#each choices as v (v.id)}
      <button class="choice" class:current={v.id === currentId} onclick={() => choose(v)}>
        <span class="mono">{v.versionNumber}</span>
        <span class="chip" class:warn={v.versionType !== 'release'}>{v.versionType}</span>
        <span class="muted small">{v.loaders.join(', ')} · {v.datePublished.slice(0, 10)}</span>
      </button>
    {:else}
      {#if !loadingChoices}<div class="muted small">{targetLabel}에 맞는 버전이 없어요.</div>{/if}
    {/each}
  </div>
{/snippet}

<section class="card search">
  <h2>Modrinth에서 추가</h2>
  <div class="row">
    <select bind:value={kind}>
      <option value="mod">모드</option>
      <option value="plugin">플러그인</option>
      <option value="resourcepack">리소스팩</option>
      <option value="shader">쉐이더</option>
    </select>
    <input
      class="grow"
      bind:value={query}
      placeholder="이름으로 찾기 (예: voice chat)"
      onkeydown={(e) => e.key === 'Enter' && search()}
    />
    <button class="primary" onclick={search} disabled={app.busy}>찾기</button>
  </div>
  <p class="muted small">
    {p.minecraft}{kind === 'mod' && p.loader ? ` · ${p.loader.type}` : ''}에 맞는 것만 보여요. 넣으면 클라이언트와 서버 중 어디에
    들어갈지 자동으로 정해요.
  </p>
  {#each messages as m}<div class="note {m.tone}">{m.text}</div>{/each}
  {#if searched}
    <div class="hits">
      {#each hits as h (h.project_id)}
        <div class="hit">
          {#if h.icon_url}<img src={h.icon_url} alt="" />{:else}<div class="noicon"></div>{/if}
          <div class="grow">
            <div class="row"><strong>{h.title}</strong><span class="muted small">{h.downloads.toLocaleString()}회</span></div>
            <div class="muted small desc">{h.description}</div>
          </div>
          <button onclick={() => add(h)} disabled={app.busy || inProject(h.project_id)}>
            {inProject(h.project_id) ? '들어 있음' : '넣기'}
          </button>
        </div>
      {:else}
        <div class="muted">찾은 것이 없어요.</div>
      {/each}
      {#if total > hits.length}<div class="muted small">상위 {hits.length}개 / {total.toLocaleString()}개</div>{/if}
    </div>
  {/if}
</section>

<h2 class="list-title">들어 있는 것 ({modrinthItems.length})</h2>
{#each modrinthItems as item (item.id)}
  <section class="card item">
    <div class="row">
      <h3 class="grow">{item.name}</h3>
      <button class="ghost small link" onclick={() => openUrl(pageUrl(item))}>Modrinth</button>
      <button class="ghost danger" onclick={() => removeItem(item)}>빼기</button>
    </div>
    {#each item.notes ?? [] as n}<div class="note warn">{n}</div>{/each}
    <table>
      <tbody>
        {#each item.placements as pl, i (pl.target)}
          <tr>
            <td><span class="chip" class:accent={pl.target === CLIENT}>{targetName(p, pl.target)}</span></td>
            <td class="mono path">{pl.path}</td>
            <td>
              <button class="ghost ver" onclick={() => openPicker(item, pl.target)}>
                {pl.file?.versionNumber} <span class="muted">· {formatSize(pl.file?.size ?? 0)} ▾</span>
              </button>
            </td>
            <td>
              {#if pl.target === CLIENT}
                <select value={pl.group ?? ''} onchange={(e) => setGroup(item, i, e.currentTarget.value)}>
                  <option value="">필수</option>
                  {#each p.groups as g}<option value={g.id}>선택: {g.name}</option>{/each}
                </select>
              {/if}
            </td>
            <td>
              <button
                class="ghost danger"
                title="이 대상에서 빼기"
                onclick={() => dropPlacement(item, i)}
                disabled={item.placements.length <= 1}>×</button
              >
            </td>
          </tr>
          {#if picking?.item === item.id && picking.target === pl.target}
            <tr><td colspan="5">{@render versionList(pl.file?.versionId, targetName(p, pl.target))}</td></tr>
          {/if}
        {/each}
      </tbody>
    </table>
    {#if missingTargets(item).length > 0}
      <div class="row small wrap">
        <span class="muted">더 넣을 곳:</span>
        {#each missingTargets(item) as t}
          <button class="ghost" onclick={() => openPicker(item, t)}>+ {targetName(p, t)}</button>
        {/each}
      </div>
      {#if pickingNew(item)}
        {@render versionList(undefined, targetName(p, picking!.target))}
      {/if}
    {/if}
  </section>
{:else}
  <p class="muted">아직 아무것도 없어요. 위에서 찾아 넣으세요.</p>
{/each}

<style>
  .search {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin-bottom: 22px;
  }
  .search p {
    margin: 0;
  }
  .hits {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .hit {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px;
    border-radius: var(--radius-sm);
    background: var(--surface-2);
  }
  .hit img,
  .noicon {
    width: 40px;
    height: 40px;
    border-radius: 10px;
    flex: none;
    background: var(--surface-3);
    object-fit: cover;
  }
  .desc {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .list-title {
    margin-bottom: 10px;
  }
  .item {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-bottom: 12px;
  }
  .wrap {
    flex-wrap: wrap;
  }
  table {
    border-collapse: collapse;
    width: 100%;
  }
  td {
    padding: 4px 6px;
    vertical-align: middle;
  }
  td:first-child {
    width: 1%;
  }
  .path {
    word-break: break-all;
  }
  .ver {
    font-family: var(--mono);
    font-size: 12.5px;
    color: var(--text);
    white-space: nowrap;
  }
  .picker {
    display: flex;
    flex-direction: column;
    gap: 3px;
    max-height: 260px;
    overflow-y: auto;
    padding: 6px;
    border-radius: var(--radius-sm);
    background: var(--surface-2);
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
  .link {
    color: var(--accent-ink);
  }
</style>
