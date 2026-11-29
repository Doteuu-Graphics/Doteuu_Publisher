<script lang="ts">
  // 런처 꾸미기 (Core C-7): 서버 아이콘과 홈 배경 슬라이드.
  // 프로젝트 files/ 폴더의 이미지는 배포 폴더(또는 GitHub 릴리스)에 함께 올라가고,
  // 링크(이미지 호스팅 주소)는 그대로 적혀 그 이미지를 바꾸면 런처에도 바로 바뀌어요.
  import { onMount } from 'svelte';
  import { call, type ImageSource, type Project } from '../lib/api';
  import { app } from '../lib/state.svelte';

  const p = $derived(app.current!);
  let images = $state<string[]>([]);
  let newLink = $state('');

  onMount(async () => {
    const r = await app.run(() => call<{ entries: { path: string; dir: boolean }[] }>('files.list', { projectId: p.id }));
    images = (r?.entries ?? []).filter((e) => !e.dir && /\.(png|jpe?g|webp)$/i.test(e.path)).map((e) => e.path);
  });

  function edit(f: (d: Project) => void) {
    const d = $state.snapshot(p) as Project;
    f(d);
    app.save(d);
  }

  const label = (s: ImageSource) => (s.kind === 'file' ? s.path : s.url);
  const isLink = (s: ImageSource | undefined): s is { kind: 'link'; url: string } => s?.kind === 'link';

  function setIcon(value: string) {
    edit((d) => {
      if (!value) d.icon = undefined;
      else if (value.startsWith('https://')) d.icon = { kind: 'link', url: value };
      else d.icon = { kind: 'file', path: value };
    });
  }

  function addBanner(src: ImageSource) {
    edit((d) => {
      d.banners = [...(d.banners ?? []), src];
    });
  }

  function move(i: number, by: number) {
    edit((d) => {
      const list = d.banners ?? [];
      const j = i + by;
      if (j < 0 || j >= list.length) return;
      [list[i], list[j]] = [list[j], list[i]];
      d.banners = list;
    });
  }

  function addFromInput() {
    const v = newLink.trim();
    if (v.startsWith('https://')) addBanner({ kind: 'link', url: v });
    else if (images.includes(v)) addBanner({ kind: 'file', path: v });
    else return;
    newLink = '';
  }
</script>

<div
  class="section-title"
  title="files/ 폴더의 이미지(PNG·JPEG·WebP)는 게시할 때 함께 올라가요. 이미지 링크는 주소만 적혀서, 그 이미지를 바꾸면 런처에도 바로 바뀌어요."
>
  런처 꾸미기
</div>
<div class="group">
  <div class="item-row">
    {#if isLink(p.icon)}<img class="icon" src={p.icon.url} alt="" />{:else}<span class="icon empty-icon">{p.name.slice(0, 1)}</span>{/if}
    <div class="text"><span class="title">서버 아이콘</span><span class="desc">정사각형 이미지</span></div>
    <select
      value={p.icon ? (p.icon.kind === 'file' ? p.icon.path : 'link') : ''}
      onchange={(e) => {
        const v = e.currentTarget.value;
        if (v !== 'link') setIcon(v);
      }}
    >
      <option value="">없음 (첫 글자)</option>
      {#each images as img}<option value={img}>{img}</option>{/each}
      {#if isLink(p.icon)}<option value="link">링크</option>{/if}
    </select>
    <input class="mono" placeholder="또는 https:// 링크" onchange={(e) => e.currentTarget.value.trim() && setIcon(e.currentTarget.value.trim())} />
  </div>

  <div class="slides-row">
    <div class="row">
      <div class="text grow">
        <span class="title">배경 슬라이드</span>
        <span class="desc">16:9 · {p.banners?.length ?? 0}/20장</span>
      </div>
      <label class="secs" title="한 장 보여 주는 시간">
        <input
          type="number"
          min="3"
          max="600"
          placeholder="8"
          value={p.slideSeconds ?? ''}
          onchange={(e) => edit((d) => (d.slideSeconds = e.currentTarget.value ? Number(e.currentTarget.value) : undefined))}
        />
        <span class="muted">초마다</span>
      </label>
    </div>
    <div class="strip">
      {#each p.banners ?? [] as b, i}
        <div class="tile" title={label(b)}>
          {#if b.kind === 'link'}<img src={b.url} alt="" />{:else}<span class="fname">{b.path}</span>{/if}
          <div class="tools">
            <button onclick={() => move(i, -1)} disabled={i === 0} title="앞으로">‹</button>
            <button onclick={() => move(i, 1)} disabled={i === (p.banners?.length ?? 0) - 1} title="뒤로">›</button>
            <button class="del" onclick={() => edit((d) => d.banners!.splice(i, 1))} title="빼기">×</button>
          </div>
        </div>
      {/each}
      <div class="tile add">
        <input
          class="mono"
          list="look-images"
          bind:value={newLink}
          placeholder="이미지 링크"
          onkeydown={(e) => e.key === 'Enter' && addFromInput()}
        />
        <button onclick={addFromInput} disabled={!newLink.trim()}>더하기</button>
        <datalist id="look-images">
          {#each images as img}<option value={img}></option>{/each}
        </datalist>
      </div>
    </div>
  </div>
</div>

<style>
  .icon {
    width: 36px;
    height: 36px;
    border-radius: 10px;
    object-fit: cover;
    flex: none;
  }
  .empty-icon {
    display: grid;
    place-items: center;
    font-weight: 700;
    background: var(--accent-soft);
    color: var(--accent-ink);
  }
  .item-row select {
    width: 150px;
  }
  .slides-row {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px 16px 14px;
    border-top: 1px solid var(--separator);
  }
  .slides-row .text {
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .slides-row .title {
    font-weight: 600;
  }
  .slides-row .desc {
    font-size: 12.5px;
    color: var(--muted);
  }
  .secs {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
  }
  .secs input {
    width: 70px;
  }
  .strip {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .tile {
    position: relative;
    width: 160px;
    height: 90px;
    border-radius: 10px;
    overflow: hidden;
    background: var(--glass);
    display: grid;
    place-items: center;
  }
  .tile img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .fname {
    font-size: 12px;
    color: var(--muted);
    padding: 0 8px;
    text-align: center;
    word-break: break-all;
  }
  .tools {
    position: absolute;
    inset: auto 4px 4px auto;
    display: flex;
    gap: 2px;
    opacity: 0;
    transition: opacity 0.12s;
  }
  .tile:hover .tools {
    opacity: 1;
  }
  .tools button {
    width: 24px;
    height: 24px;
    padding: 0;
    border-radius: 7px;
    background: rgba(0, 0, 0, 0.6);
    color: #fff;
    font-size: 14px;
    line-height: 1;
  }
  .tools button.del:hover:not(:disabled) {
    background: #c42b1c;
  }
  .tile.add {
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 6px;
    padding: 8px;
    border: 1px dashed var(--glass-border);
    background: transparent;
  }
  .tile.add input {
    width: 100%;
    font-size: 12px;
    padding: 5px 8px;
  }
  .tile.add button {
    padding: 4px 10px;
    font-size: 13px;
  }
</style>
