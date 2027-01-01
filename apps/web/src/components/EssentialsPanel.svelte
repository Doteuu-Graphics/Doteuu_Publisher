<script lang="ts">
  // 내 필수 모드: 빠진 것을 한 번에 넣고, 목록을 고친다
  import { onMount } from 'svelte';
  import { addMods, type Message } from '../lib/addmods';
  import { call, CLIENT, openUrl, type Project } from '../lib/api';
  import type { Essential, EssentialState } from '../lib/essentials';
  import { app } from '../lib/state.svelte';

  let { ondone }: { ondone: (messages: Message[]) => void } = $props();
  const p = $derived(app.current!);
  let list = $state<Essential[]>([]);
  let states = $state<Record<string, EssentialState>>({});
  let open = $state(false);
  let step = $state('');

  async function load() {
    try {
      const r = await call<{ list: Essential[]; states: Record<string, EssentialState> }>('essentials.list', { projectId: p.id });
      list = r.list;
      states = r.states;
    } catch {
      /* 목록을 못 읽으면 줄을 숨긴다 */
    }
  }
  onMount(load);
  // 모드를 넣거나 빼면 다시 센다
  $effect(() => {
    void p.items.length;
    void p.modpack?.provides;
    void load();
  });

  const missing = $derived(list.filter((e) => states[e.id] === 'missing'));
  const ready = $derived(list.filter((e) => states[e.id] === 'here' || states[e.id] === 'pack').length);
  const LABEL: Record<EssentialState, string> = { here: '넣었어요', pack: '모드팩에 있어요', missing: '없어요', without: '이 서버는 제외' };

  async function add(mods: Essential[]) {
    app.error = '';
    const r = await addMods(p.id, mods, (t) => (step = t));
    if (r.project) app.replace(r.project);
    if (r.failed.length) open = true;
    await load();
    ondone(r.messages);
  }
  async function without(ids: string[], yes: boolean) {
    const r = await app.run(() => call<Project>('essentials.without', { projectId: p.id, ids, without: yes }));
    if (r) app.replace(r);
    await load();
  }
  async function saveList(next: Essential[]) {
    const r = await app.run(() => call<Essential[]>('essentials.save', { list: next }));
    if (r) await load();
  }

  /** 이 서버에 직접 넣은 플레이어용 모드 가운데 아직 목록에 없는 것 */
  const more = $derived(
    p.items.filter((i) => i.source.provider === 'modrinth' && i.source.projectType === 'mod' && i.placements.some((x) => x.target === CLIENT) && !list.some((e) => i.source.provider === 'modrinth' && e.id === i.source.projectId)),
  );
  let pick = $state('');
  function addToList() {
    const item = more.find((i) => i.id === pick);
    if (!item || item.source.provider !== 'modrinth') return;
    const both = item.placements.some((x) => x.target !== CLIENT);
    saveList([...list, { id: item.source.projectId, slug: item.source.slug, title: item.name, ...(both ? { place: 'both' as const } : {}) }]);
    pick = '';
  }
</script>

{#if list.length && Object.keys(states).length}
  <div class="item-row bar" class:lack={missing.length > 0}>
    <div class="text">
      <span class="title">내 필수 모드 <span class="muted small">{ready}/{list.length}</span></span>
      <span class="desc">{step || (missing.length ? `빠진 것: ${missing.map((e) => e.title).join(', ')}` : '빠진 것이 없어요.')}</span>
    </div>
    {#if missing.length}<button class="primary" onclick={() => add(missing)} disabled={!!step || app.busy}>{step ? '넣는 중…' : `빠진 ${missing.length}개 넣기`}</button>{/if}
    <button class="ghost" onclick={() => (open = !open)}>{open ? '접기' : '목록'}</button>
  </div>
  {#if open}
    <div class="group list">
      {#each list as e (e.id)}
        {@const s = states[e.id]}
        <div class="item-row slim">
          <div class="text">
            <span class="title">{e.title}</span>
            {#if e.why}<span class="desc">{e.why}</span>{/if}
          </div>
          <span class="chip" class:warn={s === 'missing'}>{LABEL[s] ?? ''}</span>
          {#if s === 'missing'}
            <button onclick={() => add([e])} disabled={!!step || app.busy}>넣기</button>
            <button class="ghost" onclick={() => without([e.id], true)} disabled={!!step || app.busy}>이 서버는 제외</button>
          {:else if s === 'without'}
            <button class="ghost" onclick={() => without([e.id], false)} disabled={app.busy}>제외 취소</button>
          {/if}
          <button class="ghost" onclick={() => openUrl(`https://modrinth.com/mod/${e.slug}`)}>Modrinth</button>
          <button class="ghost danger" title="모든 서버의 필수 모드 목록에서 빼요. 이미 넣은 모드는 그대로 있어요." onclick={() => saveList(list.filter((x) => x.id !== e.id))} disabled={app.busy}>목록에서 빼기</button>
        </div>
      {/each}
      <div class="item-row slim">
        <div class="text"><span class="desc">이 서버에 넣은 모드를 필수 목록에 더할 수 있어요. 목록은 모든 서버가 함께 써요.</span></div>
        <select bind:value={pick} disabled={!more.length}>
          <option value="">{more.length ? '모드 고르기' : '더할 모드가 없어요'}</option>
          {#each more as i (i.id)}<option value={i.id}>{i.name}</option>{/each}
        </select>
        <button onclick={addToList} disabled={!pick || app.busy}>더하기</button>
      </div>
    </div>
  {/if}
{/if}

<style>
  .bar {
    margin-top: 12px;
  }
  .bar.lack {
    box-shadow: inset 3px 0 0 var(--warn, #d9a441);
  }
  .bar .desc {
    white-space: normal;
  }
  .list {
    margin-top: 6px;
  }
  .slim {
    min-height: 46px;
    padding-top: 8px;
    padding-bottom: 8px;
  }
  select {
    max-width: 260px;
  }
</style>
