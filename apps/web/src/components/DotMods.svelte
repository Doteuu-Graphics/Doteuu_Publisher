<script lang="ts">
  // 도트 모드: Dot_Plugins 저장소의 공식 모드·플러그인. 한 번 넣으면 플레이어·서버·프록시에 맞는 파일이 나뉘어 들어간다.
  import type { Message } from '../lib/addmods';
  import { call, openUrl, targetName, type Project } from '../lib/api';
  import { app } from '../lib/state.svelte';

  let { ondone, onclose }: { ondone: (messages: Message[]) => void; onclose: () => void } = $props();

  interface DotMod {
    id: string;
    title: string;
    name: string;
    summary: string;
    version: string | null;
    targets: string[];
    gameVersions: string[];
    here: boolean;
  }
  const p = $derived(app.current!);
  let mods = $state<DotMod[] | null>(null);
  let page = $state('');
  let error = $state('');

  async function load() {
    error = '';
    try {
      const r = await call<{ mods: DotMod[]; page: string }>('dotmods.list', { projectId: p.id });
      mods = r.mods;
      page = r.page;
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    }
  }
  load();

  /** 넣을 수 없으면 그 이유 */
  function why(m: DotMod): string {
    if (!m.version) return `게임 ${p.minecraft}용은 아직 없어요 (${m.gameVersions.join(', ')}용)`;
    if (!m.targets.length) return '이 서버의 모드 로더·서버 종류에 맞는 파일이 없어요';
    return '';
  }

  async function add(m: DotMod) {
    const r = await app.run(() =>
      call<{ project: Project; added: { name: string }[]; skipped: { name: string; reason: string }[] }>('items.addDot', { projectId: p.id, id: m.id }),
    );
    if (!r) return;
    app.replace(r.project);
    ondone([
      { tone: 'ok', text: `넣었어요: ${r.added.map((a) => a.name).join(', ')}` },
      ...r.skipped.map((s) => ({ tone: 'warn' as const, text: `${s.name}: ${s.reason}` })),
    ]);
  }
</script>

<div class="top">
  <div class="grow">
    <div class="section-title">도트 모드</div>
    <p class="muted small">Doteuu가 만든 모드·플러그인이에요. 플레이어와 서버에 맞는 파일을 알아서 나눠 넣어요.</p>
  </div>
  {#if page}<button class="ghost" onclick={() => openUrl(page)}>GitHub</button>{/if}
  <button class="ghost" onclick={onclose} disabled={app.busy}>돌아가기</button>
</div>

{#if error}
  <div class="note warn">{error} <button class="ghost" onclick={load}>다시 시도</button></div>
{:else if !mods}
  <div class="empty">불러오는 중…</div>
{:else}
  <div class="rows">
    {#each mods as m (m.id)}
      {@const no = why(m)}
      <div class="item-row">
        <div class="text">
          <span class="title">{m.title} {#if m.version}<span class="muted small mono">{m.version}</span>{/if}</span>
          <span class="desc wrap">{m.summary}</span>
          <span class="desc wrap">{no || `넣을 곳: ${m.targets.map((t) => targetName(p, t)).join(' · ')}`}</span>
        </div>
        {#if m.here}<span class="chip">이미 있어요</span>{:else}<button class="primary" onclick={() => add(m)} disabled={!!no || app.busy}>넣기</button>{/if}
      </div>
    {:else}
      <div class="empty">아직 나온 모드가 없어요.</div>
    {/each}
  </div>
{/if}

<style>
  .top {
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
  .wrap {
    white-space: normal;
  }
</style>
