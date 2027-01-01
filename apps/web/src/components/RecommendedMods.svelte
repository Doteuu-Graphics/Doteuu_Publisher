<script lang="ts">
  // 추천 모드: 고른 것을 한 번에 넣는다. 이미 있거나 모드팩이 가져오는 것은 고를 수 없다.
  import { call, openUrl, type Project } from '../lib/api';
  import { RECOMMENDED, type Recommended } from '../lib/recommended';
  import { app } from '../lib/state.svelte';

  interface Result {
    project?: Project;
    added?: { name: string; dependency: boolean }[];
    skipped?: { name: string; reason: string }[];
    conflicts?: { name: string; with: string }[];
    needsConfirm?: boolean;
  }
  let { ondone, onclose }: { ondone: (messages: { tone: 'ok' | 'warn'; text: string }[]) => void; onclose: () => void } = $props();

  const p = $derived(app.current!);
  const all = RECOMMENDED.flatMap((g) => g.mods);
  let picked = $state<Record<string, boolean>>(Object.fromEntries(all.map((m) => [m.id, m.picked])));
  let step = $state('');

  /** 이미 있으면 그 이유 */
  function present(m: Recommended): string {
    if (p.items.some((i) => i.source.provider === 'modrinth' && i.source.projectId === m.id)) return '이미 있어요';
    if (p.modpack?.provides?.some((x) => x.projectId === m.id)) return '모드팩에 있어요';
    return '';
  }
  const chosen = $derived(all.filter((m) => picked[m.id] && !present(m)));

  async function add() {
    const list = [...chosen];
    const names: string[] = [];
    const messages: { tone: 'ok' | 'warn'; text: string }[] = [];
    for (const [i, m] of list.entries()) {
      step = `${m.title} 넣는 중 (${i + 1}/${list.length})`;
      try {
        const r = await call<Result>('items.addModrinth', { projectId: p.id, modrinthId: m.id, place: m.place ?? null });
        if (r.needsConfirm) {
          messages.push({ tone: 'warn', text: `${m.title}: ${(r.conflicts ?? []).map((c) => c.with).join(', ')}와(과) 함께 쓸 수 없다고 해서 넣지 않았어요.` });
          continue;
        }
        if (r.project) app.replace(r.project);
        names.push(...(r.added ?? []).map((a) => a.name));
        for (const s of r.skipped ?? []) messages.push({ tone: 'warn', text: `${s.name}: ${s.reason}` });
      } catch (e) {
        messages.push({ tone: 'warn', text: `${m.title}: ${e instanceof Error ? e.message : String(e)}` });
      }
    }
    step = '';
    if (names.length) messages.unshift({ tone: 'ok', text: `넣었어요: ${names.join(', ')}` });
    ondone(messages);
  }
</script>

<div class="top">
  <div class="grow">
    <div class="section-title">추천 모드</div>
    <p class="muted small">친구끼리 하는 서버에 더하면 좋은 모드예요. 서버와 플레이어 중 필요한 쪽에 알아서 나눠 넣고, 함께 있어야 하는 모드도 같이 넣어요.</p>
  </div>
  <button class="ghost" onclick={onclose} disabled={!!step}>돌아가기</button>
</div>

{#each RECOMMENDED as g}
  <div class="section-title">{g.title}</div>
  <div class="rows">
    {#each g.mods as m (m.id)}
      {@const have = present(m)}
      <div class="item-row">
        <label class="pick" class:have={!!have}>
          <input type="checkbox" bind:checked={picked[m.id]} disabled={!!have || !!step} />
          <span class="text">
            <span class="title">{m.title}</span>
            <span class="why">{m.why}</span>
            {#if m.note}<span class="why muted">{m.note}</span>{/if}
          </span>
        </label>
        {#if have}<span class="chip">{have}</span>{/if}
        <button class="ghost" onclick={() => openUrl(`https://modrinth.com/mod/${m.slug}`)}>Modrinth</button>
      </div>
    {/each}
  </div>
{/each}

<div class="foot">
  <span class="grow muted small">{step}</span>
  <button class="primary" onclick={add} disabled={!chosen.length || !!step || app.busy}>{step ? '넣는 중…' : chosen.length ? `${chosen.length}개 넣기` : '골라 주세요'}</button>
</div>

<style>
  .top,
  .foot {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .top .section-title {
    margin-top: 0;
  }
  .top p {
    margin: 0;
  }
  .foot {
    margin-top: 16px;
  }
  .pick {
    display: flex;
    flex: 1;
    min-width: 0;
    align-items: flex-start;
    gap: 12px;
    cursor: pointer;
  }
  .pick.have {
    cursor: default;
    opacity: 0.6;
  }
  .pick input {
    flex: none;
    margin-top: 3px;
  }
  .pick .text {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .pick .title {
    font-weight: 600;
  }
  .why {
    font-size: 13px;
    white-space: normal;
  }
</style>
