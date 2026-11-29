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

  const label = (s: ImageSource) => (s.kind === 'file' ? `files/${s.path}` : s.url);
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
</script>

<section class="card">
  <h3>런처 꾸미기</h3>
  <p class="muted small">
    플레이어 런처의 서버 아이콘과 홈 배경 슬라이드예요. <span class="mono">files/</span> 폴더의 이미지(PNG·JPEG·WebP)는 게시할 때 함께 올라가고,
    이미지 호스팅 링크는 주소만 적혀서 그 이미지를 바꾸면 런처에도 바로 바뀌어요. 바꾼 뒤 다시 게시하면 런처가 새로 불러와요.
  </p>

  <div class="block">
    <span class="title">서버 아이콘 (정사각형 권장)</span>
    <div class="row">
      {#if isLink(p.icon)}<img class="thumb icon" src={p.icon.url} alt="" />{/if}
      <select
        class="grow"
        value={p.icon ? (p.icon.kind === 'file' ? p.icon.path : 'link') : ''}
        onchange={(e) => {
          const v = e.currentTarget.value;
          if (v !== 'link') setIcon(v);
        }}
      >
        <option value="">없음 (서버 이름 첫 글자)</option>
        {#each images as img}<option value={img}>files/{img}</option>{/each}
        {#if isLink(p.icon)}<option value="link">링크: {p.icon.url}</option>{/if}
      </select>
    </div>
    <div class="row">
      <input class="grow mono" placeholder="또는 이미지 링크 https://…" onchange={(e) => e.currentTarget.value.trim() && setIcon(e.currentTarget.value.trim())} />
    </div>
  </div>

  <div class="block">
    <span class="title">배경 슬라이드 ({p.banners?.length ?? 0}/20, 16:9 권장)</span>
    {#each p.banners ?? [] as b, i}
      <div class="row slide">
        <span class="muted small num">{i + 1}</span>
        {#if b.kind === 'link'}<img class="thumb" src={b.url} alt="" />{:else}<span class="thumb file">파일</span>{/if}
        <span class="mono grow name">{label(b)}</span>
        <button class="ghost" onclick={() => move(i, -1)} disabled={i === 0} title="앞으로">↑</button>
        <button class="ghost" onclick={() => move(i, 1)} disabled={i === (p.banners?.length ?? 0) - 1} title="뒤로">↓</button>
        <button class="ghost danger" onclick={() => edit((d) => d.banners!.splice(i, 1))}>빼기</button>
      </div>
    {:else}
      <p class="muted small">없으면 런처가 기본 색 배경을 보여 줘요.</p>
    {/each}
    <div class="row">
      <select
        class="grow"
        onchange={(e) => {
          const v = e.currentTarget.value;
          if (v) addBanner({ kind: 'file', path: v });
          e.currentTarget.value = '';
        }}
      >
        <option value="">+ files/ 폴더의 이미지 더하기</option>
        {#each images as img}<option value={img}>files/{img}</option>{/each}
      </select>
    </div>
    <div class="row">
      <input class="grow mono" bind:value={newLink} placeholder="+ 이미지 링크 https://…" />
      <button
        disabled={!newLink.trim().startsWith('https://')}
        onclick={() => {
          addBanner({ kind: 'link', url: newLink.trim() });
          newLink = '';
        }}>더하기</button
      >
    </div>
    <label class="row small">
      <span class="muted">한 장 보여 주는 시간</span>
      <input
        class="secs"
        type="number"
        min="3"
        max="600"
        placeholder="8"
        value={p.slideSeconds ?? ''}
        onchange={(e) => edit((d) => (d.slideSeconds = e.currentTarget.value ? Number(e.currentTarget.value) : undefined))}
      />
      <span class="muted">초</span>
    </label>
  </div>
  {#if images.length === 0}
    <p class="muted small">프로젝트의 files/ 폴더에 이미지를 넣으면 여기서 고를 수 있어요(직접 만든 파일 탭의 폴더).</p>
  {/if}
</section>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: 12px;
    margin-bottom: 12px;
  }
  p {
    margin: 0;
  }
  .block {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .title {
    font-size: 13px;
    font-weight: 600;
    color: var(--muted);
  }
  .thumb {
    width: 64px;
    height: 36px;
    object-fit: cover;
    border-radius: 6px;
    background: var(--glass);
    flex: none;
    display: grid;
    place-items: center;
    font-size: 11px;
    color: var(--muted);
  }
  .thumb.icon {
    width: 36px;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .num {
    width: 16px;
    text-align: right;
  }
  .secs {
    width: 80px;
  }
</style>
