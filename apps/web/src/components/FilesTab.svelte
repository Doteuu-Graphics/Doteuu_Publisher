<script lang="ts">
  import { onMount } from 'svelte';
  import { call, CLIENT, formatSize, targetName, type Item, type Project } from '../lib/api';
  import { app } from '../lib/state.svelte';

  const p = $derived(app.current!);

  interface Entry {
    path: string;
    dir: boolean;
    size: number;
  }
  let dir = $state('');
  let entries = $state<Entry[]>([]);
  // 넣기 전에 고를 값 (파일마다)
  let drafts = $state<Record<string, { dest: string; target: string; sync: 'enforce' | 'initial' }>>({});

  async function load() {
    const r = await app.run(() => call<{ dir: string; entries: Entry[] }>('files.list', { projectId: p.id }));
    if (!r) return;
    dir = r.dir;
    entries = r.entries;
    for (const e of r.entries) {
      drafts[e.path] ??= { dest: e.path, target: CLIENT, sync: e.path === 'options.txt' ? 'initial' : 'enforce' };
    }
  }
  onMount(load);

  const localItems = $derived(p.items.filter((i) => i.source.provider === 'local'));
  const used = $derived(new Set(localItems.map((i) => (i.source.provider === 'local' ? i.source.path : ''))));
  // 폴더 안의 파일은 그 폴더를 넣었으면 따로 보이지 않게
  const insideUsed = (path: string) => [...used].some((u) => path.startsWith(`${u}/`));
  const shown = $derived(entries.filter((e) => !insideUsed(e.path)));

  async function add(e: Entry) {
    const d = drafts[e.path];
    const r = await app.run(() =>
      call<Project>('items.addLocal', { projectId: p.id, path: e.path, dest: d.dest.trim(), target: d.target, sync: d.sync }),
    );
    if (r) app.replace(r);
  }

  function edit(item: Item, f: (pl: Item['placements'][number]) => void) {
    const draft = $state.snapshot(p) as Project;
    f(draft.items.find((x) => x.id === item.id)!.placements[0]);
    app.save(draft);
  }

  async function remove(item: Item) {
    const r = await app.run(() => call<Project>('items.remove', { projectId: p.id, itemId: item.id }));
    if (r) app.replace(r);
  }

  const destinations = $derived([CLIENT, ...p.targets.map((t) => t.id)]);
</script>

<section class="card intro">
  <h2>직접 만든 파일</h2>
  <p class="muted small">
    설정 폴더, 조작키를 바꾼 <span class="mono">options.txt</span> 같은 파일을 아래 폴더에 넣으면 여기에 보여요. 폴더를 넣으면
    묶음(ZIP)으로 보내고 받는 쪽에서 그 폴더를 똑같이 맞춰요.
  </p>
  <div class="row">
    <code class="mono grow">{dir}</code>
    <button onclick={load} disabled={app.busy}>다시 읽기</button>
  </div>
</section>

<h2 class="list-title">들어 있는 파일 ({localItems.length})</h2>
{#each localItems as item (item.id)}
  {@const pl = item.placements[0]}
  <section class="card row item">
    <span class="mono grow">files/{item.source.provider === 'local' ? item.source.path : ''}</span>
    <span class="muted">→</span>
    <select value={pl.target} onchange={(e) => edit(item, (x) => (x.target = e.currentTarget.value))}>
      {#each destinations as t}<option value={t}>{targetName(p, t)}</option>{/each}
    </select>
    <input
      class="mono dest"
      value={pl.path}
      onchange={(e) => edit(item, (x) => (x.path = e.currentTarget.value.trim()))}
    />
    <select
      value={pl.sync ?? 'enforce'}
      onchange={(e) => edit(item, (x) => (x.sync = e.currentTarget.value as 'enforce' | 'initial'))}
    >
      <option value="enforce">늘 맞춤</option>
      <option value="initial">처음 한 번만</option>
    </select>
    <button class="ghost danger" onclick={() => remove(item)}>빼기</button>
  </section>
{:else}
  <p class="muted">아직 없어요.</p>
{/each}

<h2 class="list-title">폴더에 있는 것</h2>
<section class="card">
  {#each shown as e (e.path)}
    {#if !used.has(e.path)}
      {@const d = drafts[e.path]}
      <div class="row entry">
        <span class="mono grow">{e.path}{e.dir ? '/' : ''} <span class="muted">{e.dir ? '폴더' : formatSize(e.size)}</span></span>
        {#if d}
          <select bind:value={d.target}>
            {#each destinations as t}<option value={t}>{targetName(p, t)}</option>{/each}
          </select>
          <input class="mono dest" bind:value={d.dest} title="받는 쪽에서 놓을 곳" />
          <select bind:value={d.sync}>
            <option value="enforce">늘 맞춤</option>
            <option value="initial">처음 한 번만</option>
          </select>
        {/if}
        <button onclick={() => add(e)} disabled={app.busy}>넣기</button>
      </div>
    {/if}
  {:else}
    <p class="muted small">폴더가 비어 있어요.</p>
  {/each}
</section>

<style>
  .intro {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-bottom: 20px;
  }
  .intro p {
    margin: 0;
  }
  code {
    background: var(--surface-2);
    padding: 6px 10px;
    border-radius: var(--radius-xs);
    word-break: break-all;
  }
  .list-title {
    margin: 0 0 10px;
  }
  .item {
    margin-bottom: 8px;
    padding: 10px 14px;
  }
  .entry {
    padding: 4px 0;
  }
  .dest {
    width: 220px;
  }
</style>
