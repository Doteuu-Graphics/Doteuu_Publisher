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

  <div class="section-title">화면</div>
  <div class="group">
    <div class="item-row">
      <div class="text"><span class="title">테마</span></div>
      <div class="seg">
        {#each choices as c}
          <button class:on={theme === c.id} onclick={() => ((theme = c.id), applyTheme(c.id))}>{c.label}</button>
        {/each}
      </div>
    </div>
  </div>

  <div class="section-title">데이터</div>
  <div class="group">
    <div class="item-row">
      <div class="text">
        <span class="title">데이터 폴더</span>
        <span class="desc mono" title="프로젝트, 직접 만든 파일, 번역, 받아 둔 원본 파일">{app.dataDir}</span>
      </div>
    </div>
  </div>

  <div class="section-title">정보</div>
  <div class="group">
    <div class="item-row">
      <div class="text">
        <span class="title">Dot Publisher {version}</span>
        <span class="desc">Powered by Dot. Publisher &amp; Dot. Core</span>
      </div>
    </div>
  </div>
  <p class="legal">
    Copyright (C) 2026 Doteuu · GNU GPL v3.0 (추가 조항 포함), 보증 없음 · github.com/Doteuu-Graphics/Doteuu_Publisher<br />
    Not an official Minecraft product. Not affiliated with Mojang or Microsoft.
  </p>
</div>

<style>
  .wrap {
    max-width: 720px;
  }
  h1 {
    margin: 4px 0 20px;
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
  .legal {
    margin: 14px 2px 0;
    font-size: 12px;
    color: var(--muted);
  }
</style>
