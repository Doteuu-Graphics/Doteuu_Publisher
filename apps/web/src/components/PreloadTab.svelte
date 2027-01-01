<script lang="ts">
  // 프리로드: 모드를 켜 보지 않고 jar 안을 읽어 한글화·조작키·명령어·설정을 미리 정한다 (crates/dp-core/src/preload.rs)
  import { onMount } from 'svelte';
  import { call } from '../lib/api';
  import type { Scan } from '../lib/preload';
  import { app } from '../lib/state.svelte';
  import PreloadCommands from './PreloadCommands.svelte';
  import PreloadConfigs from './PreloadConfigs.svelte';
  import PreloadGuide from './PreloadGuide.svelte';
  import PreloadKeys from './PreloadKeys.svelte';
  import PreloadTexts from './PreloadTexts.svelte';

  const p = $derived(app.current!);
  let scan = $state<Scan | null>(null);
  let step = $state('');
  let view = $state<'texts' | 'keys' | 'commands' | 'configs' | 'guide'>('texts');

  const sum = (f: (j: Scan['jars'][number]) => number) => (scan?.jars ?? []).reduce((n, j) => n + f(j), 0);

  async function load(download = false) {
    let timer = 0;
    if (download) {
      step = '모드 읽는 중…';
      timer = window.setInterval(async () => {
        try {
          step = (await call<{ text: string | null }>('publish.progress')).text ?? step;
        } catch {
          // 다음에 다시
        }
      }, 700);
    }
    const r = await app.run(() => call<Scan>('preload.scan', { projectId: p.id, download }));
    window.clearInterval(timer);
    step = '';
    if (r) scan = r;
  }
  onMount(load);
</script>

{#if !scan}
  <div class="empty">살펴보는 중…</div>
{:else}
  <div class="item-row">
    <div class="text">
      <span class="title">
        {#if scan.jars.length}모드·플러그인 {scan.jars.length}개를 읽었어요{#if scan.waiting}<span class="muted small">&nbsp;· {scan.waiting}개 남음</span>{/if}
        {:else if scan.waiting}모드·플러그인 {scan.waiting}개의 안을 먼저 읽어요
        {:else}읽을 모드·플러그인이 없어요{/if}
      </span>
      <span class="desc wrap">
        {#if step}{step}
        {:else if scan.waiting}파일을 내려받아 안을 읽어요. 실행하지는 않아요. 모드팩이 크면 몇 분 걸릴 수 있어요.
        {:else if scan.jars.length}켜 보지 않고 파일 안만 읽은 결과예요.{:else}모드·플러그인 탭에서 먼저 넣으세요.{/if}
      </span>
    </div>
    {#if scan.waiting}<button class="primary" onclick={() => load(true)} disabled={!!step || app.busy}>{step ? '읽는 중…' : '모드 읽기'}</button>{/if}
  </div>
  {#if scan.failed.length}
    <p class="note warn">읽지 못한 것: {scan.failed.map((f) => `${f.name} (${f.reason})`).join(', ')}</p>
  {/if}

  {#if scan.jars.length}
    <div class="seg bar">
      <button class:on={view === 'texts'} onclick={() => (view = 'texts')}>한글화 <span class="n">{sum((j) => j.missing).toLocaleString()}줄 남음</span></button>
      <button class:on={view === 'keys'} onclick={() => (view = 'keys')}>조작키 <span class="n">{sum((j) => j.keys)}</span></button>
      <button class:on={view === 'commands'} onclick={() => (view = 'commands')}>명령어 <span class="n">한글 {scan.aliases.length}</span></button>
      <button class:on={view === 'configs'} onclick={() => (view = 'configs')}>설정 파일 <span class="n">{sum((j) => j.configs.length) + scan.packConfigs.length}</span></button>
      <button class:on={view === 'guide'} onclick={() => (view = 'guide')}>모아 보기</button>
    </div>
    {#if view === 'texts'}<PreloadTexts {scan} reload={() => load()} />
    {:else if view === 'keys'}<PreloadKeys />
    {:else if view === 'commands'}<PreloadCommands {scan} reload={() => load()} />
    {:else if view === 'configs'}<PreloadConfigs {scan} />
    {:else}<PreloadGuide {scan} />{/if}
  {/if}
{/if}

<style>
  .wrap {
    white-space: normal;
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
    padding: 5px 14px;
    font-size: 13px;
    color: var(--muted);
  }
  .seg button.on {
    background: var(--glass-strong);
    color: var(--text);
    font-weight: 600;
  }
  .bar {
    margin: 16px 0;
    width: fit-content;
  }
  .n {
    font-size: 12px;
    opacity: 0.75;
    margin-left: 4px;
  }
</style>
