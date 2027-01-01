<script lang="ts">
  // 모드별 한글 명령어와 조작키를 한곳에 모아 보고, 플레이어에게 나눠 줄 글·그림으로 만든다
  import { onMount } from 'svelte';
  import { call, saveImage } from '../lib/api';
  import { asText, draw, GAME, gather, png, type GuideGroup, type GuideRow, type KeyRow, type Look, type OwnRow, SERVER } from '../lib/guide';
  import type { Scan } from '../lib/preload';
  import { app } from '../lib/state.svelte';

  let { scan }: { scan: Scan } = $props();

  const p = $derived(app.current!);
  let keys = $state<KeyRow[] | null>(null);
  let title = $state('');
  let look = $state<Look>('dark');
  let kind = $state<'all' | 'command' | 'key'>('all');
  let find = $state('');
  let note = $state('');
  // 안내에서 뺀 줄과 직접 적은 줄. 이 PC에만 기억한다
  let off = $state<string[]>([]);
  let own = $state<OwnRow[]>([]);
  let text = $state('');
  let aside = $state('');

  const store = $derived(`guide:${p.id}`);
  const all = $derived(gather(scan, keys ?? [], own));
  const has = (r: GuideRow) => !off.includes(r.id);
  const part = (keep: (r: GuideRow, g: GuideGroup) => boolean) =>
    all.groups.map((g) => ({ ...g, rows: g.rows.filter((r) => keep(r, g)) })).filter((g) => g.rows.length);
  const shown = $derived.by(() => {
    const q = find.trim().toLowerCase();
    return part((r, g) => (kind === 'all' || r.kind === kind) && (!q || `${g.name} ${r.text} ${r.aside}`.toLowerCase().includes(q)));
  });
  // 찾기는 화면에서만 좁히고, 안내에는 고른 것이 모두 들어간다
  const picked = $derived(part((r) => has(r) && (kind === 'all' || r.kind === kind)));
  const count = (k: GuideRow['kind']) => picked.reduce((n, g) => n + g.rows.filter((r) => r.kind === k).length, 0);

  onMount(async () => {
    title = `${p.name} 명령어와 조작키`;
    const r = await app.run(() => call<{ keys: KeyRow[] }>('preload.keys', { projectId: p.id }));
    keys = r?.keys ?? [];
    const saved = localStorage.getItem(store);
    if (saved) ({ off, own } = JSON.parse(saved) as { off: string[]; own: OwnRow[] });
    // 처음에는 게임 기본 키만 빼 둔다
    else off = all.groups.filter((g) => g.name === GAME).flatMap((g) => g.rows.map((r) => r.id));
  });

  function flip(rows: GuideRow[], on: boolean) {
    const ids = rows.map((r) => r.id);
    off = on ? off.filter((id) => !ids.includes(id)) : [...new Set([...off, ...ids])];
    keep();
  }
  const keep = () => localStorage.setItem(store, JSON.stringify({ off, own }));

  function add() {
    const row = { text: text.trim(), aside: aside.trim() };
    own = [...own.filter((o) => o.text !== row.text), row];
    text = aside = '';
    keep();
  }
  function drop(r: GuideRow) {
    own = own.filter((o) => `o:${o.text}` !== r.id);
    keep();
  }

  async function tell(work: () => Promise<string | null>) {
    try {
      note = (await work()) ?? '';
    } catch (e) {
      note = `하지 못했어요: ${e instanceof Error ? e.message : String(e)}`;
    }
  }
  const copyText = () =>
    tell(async () => {
      await navigator.clipboard.writeText(asText(title, picked));
      return '글로 복사했어요. 디스코드나 공지에 붙여 넣으세요.';
    });
  const copyImage = () =>
    tell(async () => {
      await navigator.clipboard.write([new ClipboardItem({ 'image/png': png(draw(title, picked, look)) })]);
      return '그림을 복사했어요. 디스코드에 바로 붙여 넣을 수 있어요.';
    });
  const save = () =>
    tell(async () => {
      const where = await saveImage(`${p.name} 안내.png`, await png(draw(title, picked, look)));
      return where && `저장했어요: ${where}`;
    });
</script>

{#if keys}
  <div class="item-row top">
    <input class="grow" placeholder="안내 제목" bind:value={title} />
    <div class="seg">
      <button class:on={look === 'dark'} onclick={() => (look = 'dark')}>어둡게</button>
      <button class:on={look === 'light'} onclick={() => (look = 'light')}>밝게</button>
    </div>
    <button onclick={copyText} disabled={!picked.length}>글 복사</button>
    <button onclick={copyImage} disabled={!picked.length}>그림 복사</button>
    <button class="primary" onclick={save} disabled={!picked.length}>그림 저장</button>
  </div>
  <p class="note">
    {note || `안내에 명령어 ${count('command')}개, 조작키 ${count('key')}개가 들어가요. 체크를 끄면 빠져요.${all.noKey ? ` 키가 정해지지 않은 동작 ${all.noKey}개는 넣지 않았어요.` : ''}`}
  </p>
  <div class="item-row">
    <div class="seg">
      <button class:on={kind === 'all'} onclick={() => (kind = 'all')}>모두</button>
      <button class:on={kind === 'command'} onclick={() => (kind = 'command')}>명령어만</button>
      <button class:on={kind === 'key'} onclick={() => (kind = 'key')}>조작키만</button>
    </div>
    <input class="grow" placeholder="모드, 하는 일, 키로 찾기" bind:value={find} />
  </div>
  <form class="item-row" onsubmit={(e) => (e.preventDefault(), add())}>
    <input class="grow" placeholder="직접 넣기: 하는 일이나 /명령어 (예: 도트 폰 열기)" maxlength="80" bind:value={text} />
    <input placeholder="키나 설명 (예: Shift + F)" maxlength="40" bind:value={aside} />
    <button disabled={!text.trim()}>더하기</button>
  </form>
  <div class="cards">
    {#each shown as g (g.name)}
      <section>
        <label class="head">
          <input type="checkbox" checked={g.rows.some(has)} onchange={(e) => flip(g.rows, e.currentTarget.checked)} />
          <span>{g.name}</span>
        </label>
        {#each g.rows as r (r.id)}
          <label class:off={!has(r)}>
            <input type="checkbox" checked={has(r)} onchange={(e) => flip([r], e.currentTarget.checked)} />
            <span class:cmd={r.kind === 'command'}>{r.text}</span>
            {#if r.aside}{#if r.kind === 'key'}<kbd>{r.aside}</kbd>{:else}<small class="mono">{r.aside}</small>{/if}{/if}
            {#if g.name === SERVER && r.id.startsWith('o:')}<button class="ghost danger" onclick={() => drop(r)}>빼기</button>{/if}
          </label>
        {/each}
      </section>
    {:else}
      <div class="empty">{find ? '찾는 것이 없어요.' : '아직 모을 명령어나 조작키가 없어요.'}</div>
    {/each}
  </div>
{/if}

<style>
  .grow {
    flex: 1;
    min-width: 0;
  }
  .top {
    flex-wrap: wrap;
  }
  .seg {
    display: inline-flex;
    background: var(--field);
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
    background: var(--glass-strong);
    color: var(--text);
    font-weight: 600;
  }
  .cards {
    columns: 300px;
    column-gap: 12px;
    margin-top: 12px;
  }
  section {
    break-inside: avoid;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    padding: 12px 14px;
    margin-bottom: 12px;
  }
  label {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 4px 0;
    font-size: 13.5px;
    cursor: pointer;
  }
  label span {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .head {
    font-weight: 650;
    color: var(--accent-ink);
    padding-bottom: 6px;
  }
  .cmd {
    font-weight: 650;
  }
  .off span,
  .off kbd,
  .off small {
    opacity: 0.4;
  }
  kbd {
    font: 600 12px/1.5 inherit;
    font-family: inherit;
    background: var(--glass-strong);
    border: 1px solid var(--glass-border);
    border-radius: 6px;
    padding: 1px 8px;
    white-space: nowrap;
  }
  small {
    color: var(--muted);
  }
</style>
