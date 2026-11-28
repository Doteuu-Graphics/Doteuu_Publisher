<script lang="ts">
  import { app } from '../lib/state.svelte';
  import { applyTheme, loadTheme, type Theme } from '../lib/theme';

  let { version }: { version: string } = $props();
  let theme = $state<Theme>(loadTheme());
  const choices: { id: Theme; label: string }[] = [
    { id: 'system', label: '시스템' },
    { id: 'dark', label: '어둡게' },
    { id: 'light', label: '밝게' },
  ];
</script>

<div class="wrap">
  <h1>설정</h1>
  <section class="card">
    <h3>화면</h3>
    <div class="row">
      <span class="grow muted small">테마</span>
      <div class="seg">
        {#each choices as c}
          <button class:on={theme === c.id} onclick={() => ((theme = c.id), applyTheme(c.id))}>{c.label}</button>
        {/each}
      </div>
    </div>
  </section>
  <section class="card">
    <h3>데이터</h3>
    <p class="muted small">프로젝트, 직접 만든 파일, 번역, 받아 둔 원본 파일이 이 폴더에 있어요.</p>
    <code class="mono">{app.dataDir}</code>
  </section>
  <section class="card">
    <h3>정보</h3>
    <p class="small">Dot Publisher {version}</p>
    <p class="muted small">Powered by Dot. Publisher &amp; Dot. Core · Designed and developed by Doteuu.</p>
    <p class="muted small">Not an official Minecraft product. Not affiliated with Mojang or Microsoft.</p>
  </section>
</div>

<style>
  .wrap {
    max-width: 720px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  section {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  p {
    margin: 0;
  }
  code {
    background: var(--field);
    padding: 6px 10px;
    border-radius: var(--radius-xs);
    word-break: break-all;
  }
  .seg {
    display: inline-flex;
    background: var(--glass);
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
    background: var(--surface-2);
    color: var(--text);
    font-weight: 600;
  }
</style>
