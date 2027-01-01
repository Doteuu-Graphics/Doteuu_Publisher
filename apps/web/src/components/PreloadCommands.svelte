<script lang="ts">
  // 모드·플러그인의 명령어를 모아 한글 이름을 붙인다 (모드 서버: Command Aliases, Paper: commands.yml)
  import { call, targetName, type Project } from '../lib/api';
  import { addMods, type Message } from '../lib/addmods';
  import type { Alias, Scan } from '../lib/preload';
  import { app } from '../lib/state.svelte';

  let { scan, reload }: { scan: Scan; reload: () => Promise<void> } = $props();

  const p = $derived(app.current!);
  const aliases = $derived(scan.aliases);
  const mods = $derived(scan.jars.filter((j) => j.commands.length).sort((a, b) => a.name.localeCompare(b.name)));
  const taken = $derived(new Set(aliases.map((a) => a.command)));
  let alias = $state('');
  let command = $state('');
  let open = $state('');
  let pasted = $state('');
  let asking = $state(false);
  let note = $state('');
  let messages = $state<Message[]>([]);
  let step = $state('');
  let field = $state<HTMLInputElement>();
  const noSupport = $derived(p.targets.filter((t) => t.role !== 'proxy' && t.software.name === 'vanilla'));

  async function save(list: Alias[]) {
    const r = await app.run(() => call<{ project: Project }>('preload.setAliases', { projectId: p.id, aliases: list }));
    if (!r) return false;
    app.replace(r.project);
    await reload();
    return true;
  }

  const clean = (s: string) => s.trim().replace(/^\/+/, '').trim();

  async function add() {
    if (await save([...aliases, { alias: clean(alias), command: clean(command) }])) {
      alias = '';
      command = '';
    }
  }

  function use(path: string[]) {
    command = path.join(' ');
    field?.focus();
  }

  async function copyPrompt() {
    const list = mods.map((m) => `${m.name}: ${m.commands.map((c) => `/${c.join(' ')}`).join(', ')}`).join('\n');
    const prompt = [
      '마인크래프트 서버의 모드·플러그인 명령어 목록입니다. 친구들이 자주 쓸 만한 것에 짧은 한글 이름을 붙여 주세요.',
      '- 한글 이름은 띄어쓰기·기호 없이 2~6자. 서로 겹치지 않게.',
      '- 관리자만 쓰는 것, 시험·설정용 명령은 뺍니다.',
      '- 명령어는 목록에 있는 그대로 쓰고 새로 만들지 않습니다.',
      '- 설명 없이 JSON 코드 블록 하나로 돌려주세요: {"한글이름": "원래 명령어(앞의 / 없이)"}',
      '',
      list,
    ].join('\n');
    try {
      await navigator.clipboard.writeText(prompt);
      note = '안내문과 명령어 목록을 복사했어요. AI의 답을 아래에 붙여 넣으세요.';
      asking = true;
    } catch {
      note = '복사하지 못했어요.';
    }
  }

  async function paste() {
    let got: Record<string, unknown>;
    try {
      got = JSON.parse(pasted.slice(pasted.indexOf('{'), pasted.lastIndexOf('}') + 1));
    } catch {
      note = '답에서 JSON을 찾지 못했어요.';
      return;
    }
    // AI가 지어낸 명령은 넣지 않는다
    const known = new Set(mods.flatMap((m) => m.commands.map((c) => c.join(' '))));
    const have = new Set(aliases.map((a) => a.alias));
    const all = Object.entries(got).flatMap(([a, c]) => (typeof c === 'string' ? [{ alias: clean(a), command: clean(c) }] : []));
    const fresh = all.filter((a) => known.has(a.command) && !have.has(a.alias));
    if (!fresh.length) {
      note = '더할 것이 없어요. 목록에 없는 명령이거나 이미 있는 이름이에요.';
      return;
    }
    if (await save([...aliases, ...fresh])) {
      note = `${fresh.length}개를 더했어요.${all.length > fresh.length ? ` 목록에 없거나 이미 있는 ${all.length - fresh.length}개는 뺐어요.` : ''}`;
      pasted = '';
      asking = false;
    }
  }

  async function addMod() {
    const r = await addMods(p.id, [{ id: 'dHTBnV1v', title: 'Command Aliases', place: 'server' }], (t) => (step = t));
    if (r.project) app.replace(r.project);
    messages = r.messages;
    await reload();
  }
</script>

{#if scan.aliasesWithoutMod.length}
  <div class="item-row lack">
    <div class="text">
      <span class="title">Command Aliases 모드가 필요해요</span>
      <span class="desc wrap">{scan.aliasesWithoutMod.map((t) => targetName(p, t)).join(', ')}: 모드 서버에서는 이 모드가 한글 명령어를 원래 명령어로 이어 줘요.</span>
    </div>
    <button class="primary" onclick={addMod} disabled={!!step || app.busy}>{step || '서버에 넣기'}</button>
  </div>
{/if}
{#each messages as m (m.text)}<p class="note {m.tone}">{m.text}</p>{/each}
{#if noSupport.length}<p class="note warn">바닐라 서버({noSupport.map((t) => t.name).join(', ')})에는 한글 명령어를 넣을 방법이 없어요.</p>{/if}

<div class="item-row">
  <div class="text">
    <span class="title">한글 명령어 <span class="muted small">{aliases.length}</span></span>
    <span class="desc wrap">원래 명령어도 그대로 쓸 수 있어요. 처음 게시한 뒤에는 게임에서 한 번 쳐 보고 확인하세요.</span>
  </div>
  <button onclick={copyPrompt} disabled={!mods.length}>AI에게 이름 받기</button>
</div>
{#if note}<p class="note">{note}</p>{/if}
{#if asking}
  <div class="paste">
    <textarea rows="5" placeholder={'{"도감": "pokedex"}'} bind:value={pasted}></textarea>
    <button class="primary" onclick={paste} disabled={!pasted.trim() || app.busy}>더하기</button>
  </div>
{/if}

<div class="group list">
  {#each aliases as a (a.alias)}
    <div class="item-row slim">
      <div class="text"><span class="title">/{a.alias}</span></div>
      <span class="mono muted">/{a.command}</span>
      <button class="ghost danger" onclick={() => save(aliases.filter((x) => x.alias !== a.alias))} disabled={app.busy}>빼기</button>
    </div>
  {/each}
  <form class="item-row slim" onsubmit={(e) => (e.preventDefault(), add())}>
    <input bind:this={field} placeholder="한글 이름 (예: 도감)" bind:value={alias} />
    <span class="muted">→</span>
    <input class="grow mono" placeholder="원래 명령어 (예: pokedex)" bind:value={command} />
    <button class="primary" disabled={!clean(alias) || !clean(command) || app.busy}>더하기</button>
  </form>
</div>

<div class="section-title">찾은 명령어 <span class="chip">{mods.reduce((n, m) => n + m.commands.filter((c) => c.length === 1).length, 0)}</span></div>
<p class="muted small">파일을 읽어 찾은 것이라 빠진 것이 있을 수 있어요. 관리자만 쓰는 명령도 섞여 있어요. 누르면 위 칸에 들어가요.</p>
<div class="group">
  {#each mods as m (m.id)}
    {@const roots = m.commands.filter((c) => c.length === 1)}
    {@const deep = m.commands.filter((c) => c.length > 1)}
    <div class="item-row slim top">
      <div class="text"><span class="title">{m.name}</span></div>
      <div class="cmds">
        {#each open === m.id ? m.commands : roots.length ? roots : deep as c (c.join(' '))}
          <button class="cmd mono" class:done={taken.has(c.join(' '))} onclick={() => use(c)}>/{c.join(' ')}</button>
        {/each}
        {#if deep.length && roots.length}<button class="ghost small" onclick={() => (open = open === m.id ? '' : m.id)}>{open === m.id ? '접기' : `아래 명령 ${deep.length}개`}</button>{/if}
      </div>
    </div>
  {/each}
</div>

<style>
  .wrap {
    white-space: normal;
  }
  .lack {
    box-shadow: inset 3px 0 0 var(--warn);
    margin-bottom: 8px;
  }
  .list {
    margin-top: 6px;
  }
  .slim {
    min-height: 46px;
    padding-top: 7px;
    padding-bottom: 7px;
  }
  .item-row input.grow {
    width: auto;
  }
  .top {
    align-items: flex-start;
  }
  .top .text {
    flex: 0 0 220px;
  }
  .cmds {
    flex: 1;
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
  }
  .cmd {
    padding: 2px 9px;
    border-radius: 8px;
  }
  .cmd.done {
    background: var(--accent-soft);
    color: var(--accent-ink);
  }
  .paste {
    display: flex;
    gap: 10px;
    align-items: flex-end;
    margin: 8px 0;
  }
  .paste textarea {
    flex: 1;
  }
</style>
