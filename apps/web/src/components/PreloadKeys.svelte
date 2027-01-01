<script lang="ts">
  // 모든 모드의 조작키를 모아 겹치지 않게 나누고, 플레이어의 처음 값(options.txt)으로 보낸다
  import { onMount } from 'svelte';
  import { call, type Project } from '../lib/api';
  import { keyLabel, keyOfButton, keyOfCode, NO_KEY } from '../lib/keys';
  import { app } from '../lib/state.svelte';

  interface Binding {
    name: string;
    label: string;
    owner: string;
    game: boolean;
    default: string | null;
    value: string | null;
    screen: boolean;
    /** 모드팩이 처음 값으로 정한 키 */
    pack: boolean;
  }
  interface Move {
    name: string;
    from: string;
    to: string;
  }
  interface Keys {
    keys: Binding[];
    clashes: Record<string, string[]>;
    moves: Move[];
  }

  const p = $derived(app.current!);
  let data = $state<Keys | null>(null);
  let find = $state('');
  let only = $state<'all' | 'clash' | 'set'>('all');
  let waiting = $state('');
  let skip = $state<Record<string, boolean>>({});
  let note = $state('');
  let input = $state<HTMLInputElement>();

  const byName = $derived(new Map((data?.keys ?? []).map((k) => [k.name, k])));
  const clashing = $derived(new Set(Object.values(data?.clashes ?? {}).flat()));
  const nowOf = (k: Binding) => k.value ?? k.default;
  const set = $derived((data?.keys ?? []).filter((k) => k.value));
  const unknown = $derived((data?.keys ?? []).filter((k) => !nowOf(k)));
  const shown = $derived.by(() => {
    const q = find.trim().toLowerCase();
    return (data?.keys ?? []).filter(
      (k) =>
        (only === 'all' || (only === 'clash' ? clashing.has(k.name) : !!k.value)) &&
        (!q || `${k.label} ${k.owner} ${k.name} ${keyLabel(nowOf(k))}`.toLowerCase().includes(q)),
    );
  });

  async function load() {
    const r = await app.run(() => call<Keys>('preload.keys', { projectId: p.id }));
    if (r) data = r;
  }
  onMount(load);

  async function put(values: Record<string, string | null>) {
    const options = Object.fromEntries(Object.entries(values).map(([k, v]) => [`key_${k}`, v]));
    const r = await app.run(() => call<Project>('preload.setOptions', { projectId: p.id, values: options }));
    if (!r) return false;
    app.replace(r);
    await load();
    return true;
  }

  /** 원래 키와 같으면 따로 정하지 않은 것으로 둔다 */
  const value = (k: Binding, key: string) => (key === k.default ? null : key);

  async function apply() {
    const moves = (data?.moves ?? []).filter((m) => !skip[m.name]);
    if (await put(Object.fromEntries(moves.map((m) => [m.name, m.to])))) note = `${moves.length}개를 옮겼어요. 게시하면 처음 들어오는 플레이어부터 이 키로 시작해요.`;
  }

  function press(e: KeyboardEvent) {
    const k = byName.get(waiting);
    if (!k) return;
    e.preventDefault();
    e.stopPropagation();
    waiting = '';
    if (e.code === 'Escape') return;
    const key = keyOfCode(e.code);
    if (key) void put({ [k.name]: value(k, key) });
    else note = '게임이 모르는 키예요. 다른 키를 눌러 주세요.';
  }

  function click(e: MouseEvent) {
    const k = byName.get(waiting);
    if (!k) return;
    e.preventDefault();
    e.stopPropagation();
    waiting = '';
    void put({ [k.name]: value(k, keyOfButton(e.button)) });
  }

  /** 내 게임의 options.txt에서 키를 가져온다 */
  async function importOptions(files: FileList | null) {
    const file = files?.[0];
    if (input) input.value = '';
    if (!file) return;
    const text = await file.text();
    const list = await app.run(() => call<{ name: string; key: string }[]>('preload.readOptions', { text }));
    if (!list) return;
    const known = list.filter((x) => byName.has(x.name));
    const changed = known.filter((x) => nowOf(byName.get(x.name)!) !== x.key);
    if (!changed.length) {
      note = '지금 정한 키와 모두 같아요.';
      return;
    }
    if (!confirm(`이 서버의 모드에 있는 키 ${known.length}개 가운데 ${changed.length}개가 달라요.\n그 ${changed.length}개를 플레이어의 처음 키로 쓸까요?`)) return;
    if (await put(Object.fromEntries(changed.map((x) => [x.name, value(byName.get(x.name)!, x.key)])))) note = `${changed.length}개를 가져왔어요.`;
  }

  async function reset() {
    if (!confirm(`정한 키 ${set.length}개를 모두 지우고 모드의 원래 키로 돌릴까요?`)) return;
    await put(Object.fromEntries(set.map((k) => [k.name, null])));
    note = '';
  }
</script>

<svelte:window onkeydowncapture={press} onmousedowncapture={click} oncontextmenu={(e) => waiting && e.preventDefault()} />

{#if data}
  {@const clashes = Object.entries(data.clashes)}
  <div class="item-row">
    <div class="text">
      <span class="title">{clashes.length ? `겹치는 키 ${clashes.length}곳` : '겹치는 키가 없어요'}</span>
      <span class="desc wrap">플레이어가 처음 들어올 때 한 번만 넣어요. 그 뒤로 플레이어가 바꾼 키는 그대로 지켜요.</span>
    </div>
    <button onclick={() => input?.click()} disabled={app.busy} title="내 게임 폴더의 options.txt에서 키를 가져와요">options.txt에서 가져오기</button>
    <input bind:this={input} type="file" accept=".txt" hidden onchange={(e) => importOptions(e.currentTarget.files)} />
    {#if set.length}<button class="ghost danger" onclick={reset} disabled={app.busy}>모두 원래대로</button>{/if}
  </div>
  {#if note}<p class="note ok">{note}</p>{/if}

  {#if data.moves.length}
    <div class="section-title">
      이렇게 나누면 안 겹쳐요 <span class="chip">{data.moves.length}</span>
      <span class="grow"></span>
      <button class="primary" onclick={apply} disabled={app.busy || data.moves.every((m) => skip[m.name])}>고른 것 적용</button>
    </div>
    <div class="group">
      {#each data.moves as m (m.name)}
        {@const k = byName.get(m.name)}
        <div class="item-row slim">
          <input type="checkbox" checked={!skip[m.name]} onchange={(e) => (skip[m.name] = !e.currentTarget.checked)} aria-label={k?.label} />
          <div class="text"><span class="title">{k?.label}</span><span class="desc">{k?.owner || '마인크래프트'} · 같은 키: {(data.clashes[m.from] ?? []).filter((n) => n !== m.name).map((n) => byName.get(n)?.label).join(', ')}</span></div>
          <kbd>{keyLabel(m.from)}</kbd><span class="muted">→</span><kbd class="new">{keyLabel(m.to)}</kbd>
        </div>
      {/each}
    </div>
  {:else if clashes.length}
    <p class="note">남은 겹침은 직접 정한 키예요. 아래에서 바꿀 수 있어요.</p>
  {/if}
  {#if unknown.length}
    <p class="muted small">원래 키를 읽지 못한 것이 {unknown.length}개 있어요. 게임에서 확인하거나, 이 모드들로 한 번 켠 게임의 options.txt를 가져오면 정확해져요.</p>
  {/if}

  <div class="section-title">
    모든 조작키 <span class="chip">{data.keys.length}</span>
    <span class="grow"></span>
    <input placeholder="이름·모드·키로 찾기" bind:value={find} />
    <select bind:value={only}>
      <option value="all">모두</option>
      <option value="clash">겹치는 것</option>
      <option value="set">내가 정한 것</option>
    </select>
  </div>
  <div class="group">
    {#each shown as k (k.name)}
      <div class="item-row slim">
        <div class="text"><span class="title">{k.label}</span><span class="desc" title={k.name}>{k.owner || '마인크래프트'}{k.pack ? ' · 모드팩이 정한 키' : ''}{k.screen ? ' · 가방 화면에서만' : ''}</span></div>
        {#if clashing.has(k.name)}<span class="chip warn">겹침</span>{/if}
        {#if k.value}<span class="chip accent" title={`원래 키: ${keyLabel(k.default)}`}>정함</span>{/if}
        <button class="key" class:on={waiting === k.name} onclick={() => (waiting = waiting === k.name ? '' : k.name)} disabled={app.busy}>{waiting === k.name ? '키를 누르세요 (Esc 취소)' : keyLabel(nowOf(k))}</button>
        <button class="ghost" onclick={() => put({ [k.name]: value(k, NO_KEY) })} disabled={app.busy || nowOf(k) === NO_KEY}>비우기</button>
        <button class="ghost" onclick={() => put({ [k.name]: null })} disabled={app.busy || !k.value}>원래대로</button>
      </div>
    {:else}
      <div class="item-row slim"><span class="muted">없어요.</span></div>
    {/each}
  </div>
{/if}

<style>
  .wrap {
    white-space: normal;
  }
  .slim {
    min-height: 46px;
    padding-top: 7px;
    padding-bottom: 7px;
  }
  kbd {
    font: 600 12.5px var(--mono);
    padding: 3px 9px;
    border-radius: 7px;
    background: var(--glass);
    white-space: nowrap;
  }
  kbd.new {
    background: var(--accent-soft);
    color: var(--accent-ink);
  }
  .key {
    min-width: 104px;
  }
  .key.on {
    background: var(--accent-soft);
    color: var(--accent-ink);
  }
  .section-title input {
    width: 220px;
  }
</style>
