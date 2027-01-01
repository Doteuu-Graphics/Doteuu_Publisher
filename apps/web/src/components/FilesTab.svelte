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

  // jar는 모드·플러그인 탭의 "내 파일 넣기"가(files/jars/), 서버 설정은 그 탭이 다룬다(files/configs/)
  const elsewhere = (path: string) => /^(jars|configs)(\/|$)/.test(path);
  const localItems = $derived(p.items.filter((i) => i.source.provider === 'local' && !elsewhere(i.source.path)));
  const used = $derived(new Set(localItems.map((i) => (i.source.provider === 'local' ? i.source.path : ''))));
  // 폴더 안의 파일은 그 폴더를 넣었으면 따로 보이지 않게
  const insideUsed = (path: string) => [...used].some((u) => path.startsWith(`${u}/`));
  const shown = $derived(entries.filter((e) => !insideUsed(e.path) && !used.has(e.path) && !elsewhere(e.path)));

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

<div class="section-title">들어 있는 파일 <span class="chip">{localItems.length}</span></div>
<div class="rows">
  {#each localItems as item (item.id)}
    {@const pl = item.placements[0]}
    <div class="item-row">
      <div class="text">
        <span class="title mono">{item.source.provider === 'local' ? item.source.path : ''}</span>
        <span class="desc">{targetName(p, pl.target)} · {pl.sync === 'initial' ? '처음 한 번만' : '늘 맞춤'}</span>
      </div>
      <input class="mono" value={pl.path} title="받는 쪽에서 놓을 곳" onchange={(e) => edit(item, (x) => (x.path = e.currentTarget.value.trim()))} />
      <select class="narrow" value={pl.target} onchange={(e) => edit(item, (x) => (x.target = e.currentTarget.value))}>
        {#each destinations as t}<option value={t}>{targetName(p, t)}</option>{/each}
      </select>
      <select
        class="narrow"
        value={pl.sync ?? 'enforce'}
        onchange={(e) => edit(item, (x) => (x.sync = e.currentTarget.value as 'enforce' | 'initial'))}
      >
        <option value="enforce">늘 맞춤</option>
        <option value="initial">처음 한 번만</option>
      </select>
      <button class="icon-btn danger" title="빼기" onclick={() => remove(item)}>
        <svg viewBox="0 0 12 12" width="11" height="11"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7" stroke="currentColor" stroke-width="1.4" /></svg>
      </button>
    </div>
  {:else}
    <div class="empty">설정 폴더나 <span class="mono">options.txt</span>를 files 폴더에 두고 아래에서 넣으세요.</div>
  {/each}
</div>

<div class="section-title">
  <span class="grow">files 폴더</span>
  <button class="ghost" title={dir} onclick={load} disabled={app.busy}>다시 읽기</button>
</div>
<div class="rows">
  {#each shown as e (e.path)}
    {@const d = drafts[e.path]}
    <div class="item-row">
      <div class="text">
        <span class="title mono">{e.path}{e.dir ? '/' : ''}</span>
        <span class="desc">{e.dir ? '폴더 · ZIP으로 보내요' : formatSize(e.size)}</span>
      </div>
      {#if d}
        <input class="mono" bind:value={d.dest} title="받는 쪽에서 놓을 곳" />
        <select class="narrow" bind:value={d.target}>
          {#each destinations as t}<option value={t}>{targetName(p, t)}</option>{/each}
        </select>
        <select class="narrow" bind:value={d.sync}>
          <option value="enforce">늘 맞춤</option>
          <option value="initial">처음 한 번만</option>
        </select>
      {/if}
      <button class="primary" onclick={() => add(e)} disabled={app.busy}>넣기</button>
    </div>
  {:else}
    <div class="empty" title={dir}>폴더가 비어 있어요.</div>
  {/each}
</div>

<style>
  .item-row select.narrow {
    width: 130px;
  }
</style>
