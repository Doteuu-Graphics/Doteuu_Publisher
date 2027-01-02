<script lang="ts">
  // 이 서버의 런처 공지. 저장·삭제하면 프로젝트의 저장소에 바로 올린다 (공지만, 릴리스 없이).
  import { onMount } from 'svelte';
  import { call, type ImageSource, type Notice, type NoticeSync } from '../lib/api';
  import { fileImage, putFile } from '../lib/images';
  import { app } from '../lib/state.svelte';
  import { linkClicks, markdown } from '../lib/markdown';

  const p = $derived(app.current!);
  let items = $state<Notice[]>([]);
  let images = $state<string[]>([]);
  let editing = $state<Notice | null>(null);
  let confirmDelete = $state<string | null>(null);
  /** 본문을 런처처럼 그려 보기 (유튜브 주소 한 줄은 런처에서 영상 카드가 된다) */
  let preview = $state(false);
  let result = $state<{ tone: 'ok' | 'warn'; text: string } | null>(null);

  onMount(async () => {
    const r = await app.run(() => call<{ items: Notice[] }>('notices.list', { projectId: p.id }));
    items = r?.items ?? [];
    const f = await app.run(() => call<{ entries: { path: string; dir: boolean }[] }>('files.list', { projectId: p.id }));
    images = (f?.entries ?? []).filter((e) => !e.dir && /\.(png|jpe?g|webp|gif)$/i.test(e.path)).map((e) => e.path);
  });

  // 최신순 (고정은 위)
  const sorted = $derived(
    [...items].sort((a, b) => Number(b.pinned) - Number(a.pinned) || Date.parse(b.publishedAt) - Date.parse(a.publishedAt)),
  );

  /** 이 PC의 지금 시각. 런처는 적힌 시각을 그대로 보여 주므로 UTC(…Z)로 적지 않는다 */
  function localNow(): string {
    const d = new Date();
    const two = (n: number) => String(Math.trunc(n)).padStart(2, '0');
    const off = -d.getTimezoneOffset();
    const day = `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
    const zone = `${off < 0 ? '-' : '+'}${two(Math.abs(off) / 60)}:${two(Math.abs(off) % 60)}`;
    return `${day}T${two(d.getHours())}:${two(d.getMinutes())}:${two(d.getSeconds())}${zone}`;
  }

  function blank(): Notice {
    return { id: '', title: '', publishedAt: '', summary: '', pinned: false, body: '' };
  }

  function report(sync: NoticeSync, what: string) {
    switch (sync.published) {
      case 'github':
        result = { tone: 'ok', text: `${what} GitHub에 올렸어요. 런처는 다시 불러오거나 잠시 뒤에 보여 줘요.` };
        break;
      case 'local':
        result = { tone: 'warn', text: `${what} 배포 폴더에만 썼어요. 프로젝트 설정에서 올릴 곳을 정하면 바로 올라가요.` };
        break;
      case 'failed':
        result = { tone: 'warn', text: `${what} 저장했지만 올리지 못했어요: ${sync.error}` };
        break;
      default:
        result = { tone: 'ok', text: `${what} 저장했어요.` };
    }
  }

  async function save() {
    if (!editing) return;
    const notice = $state.snapshot(editing) as Notice;
    const isNew = !notice.id;
    const r = await app.run(() =>
      call<{ notices: { items: Notice[] }; saved: Notice; sync: NoticeSync }>('notices.save', {
        projectId: p.id,
        notice: { ...notice, publishedAt: notice.publishedAt || localNow() },
      }),
    );
    if (!r) return;
    items = r.notices.items;
    editing = null;
    report(r.sync, isNew ? '공지를 등록하고' : '공지를 고치고');
  }

  async function remove(id: string) {
    confirmDelete = null;
    const r = await app.run(() => call<{ notices: { items: Notice[] }; sync: NoticeSync }>('notices.remove', { projectId: p.id, id }));
    if (!r) return;
    items = r.notices.items;
    if (editing?.id === id) editing = null;
    report(r.sync, '공지를 지우고');
  }

  function setImage(value: string) {
    if (!editing) return;
    editing.image = !value
      ? undefined
      : value.startsWith('https://')
        ? ({ kind: 'link', url: value } as ImageSource)
        : ({ kind: 'file', path: value } as ImageSource);
  }

  let bodyBox = $state<HTMLTextAreaElement>();

  /** 이 PC에서 고른 그림을 files/launcher/에 넣고 그 경로를 돌려준다. 다른 공지가 쓰는 같은 이름의 그림은 덮지 않는다 */
  async function takePicture(e: Event): Promise<string | undefined> {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file || !editing) return;
    if (file.size > 8 * 1048576) {
      result = { tone: 'warn', text: '그림은 8MB까지 넣을 수 있습니다.' };
      return;
    }
    result = null;
    const path = await app.run(() => putFile(p.id, file, true));
    if (!path) return;
    if (!images.includes(path)) images = [...images, path];
    return path;
  }

  /** 고른 그림을 썸네일로 */
  async function pickThumbnail(e: Event) {
    const path = await takePicture(e);
    if (path) setImage(path);
  }

  /** 고른 그림을 본문의 커서 자리에 적는다 */
  async function addPicture(e: Event) {
    const path = await takePicture(e);
    if (!path || !editing) return;
    const at = bodyBox?.selectionStart ?? editing.body.length;
    const before = editing.body.slice(0, at).trimEnd();
    const after = editing.body.slice(at).trimStart();
    editing.body = `${before}${before ? '\n\n' : ''}![그림 설명](${path})\n${after ? `\n${after}` : ''}`;
  }

  /** 미리 보기에서 files/ 그림을 불러온다 */
  function pictures(node: HTMLElement) {
    for (const img of node.querySelectorAll('img')) {
      const path = img.getAttribute('src') ?? '';
      if (path && !/^[a-z]+:/i.test(path)) fileImage(p.id, decodeURI(path)).then((url) => (img.src = url), () => {});
    }
  }

  const when = (v: string) => {
    const d = new Date(v);
    return Number.isNaN(d.getTime()) ? v : d.toLocaleString('ko-KR', { dateStyle: 'medium', timeStyle: 'short' });
  };
</script>

{#if result}<div class="note {result.tone} top">{result.text}</div>{/if}

{#if editing}
  <div class="section-title">
    <span class="grow">{editing.id ? '공지 고치기' : '새 공지'}</span>
    {#if editing.publishedAt}<span class="when">{when(editing.publishedAt)}</span>{/if}
  </div>
  <div class="group">
    <div class="item-row">
      <input class="title-input" bind:value={editing.title} placeholder="제목" maxlength="100" />
    </div>
    <div class="item-row">
      <div class="text"><span class="title">요약</span><span class="desc">카드에 보이지 않는 한 줄 설명</span></div>
      <input class="wide" bind:value={editing.summary} maxlength="300" placeholder="선택" />
    </div>
    <div class="item-row">
      {#if editing.image?.kind === 'link'}<img class="thumb big" src={editing.image.url} alt="" />
      {:else if editing.image}
        {#await fileImage(p.id, editing.image.path)}<span class="thumb big blank"></span>{:then url}<img class="thumb big" src={url} alt="" />{:catch}<span class="thumb big none">그림을 찾지 못했습니다</span>{/await}
      {:else}<span class="thumb big none">없음</span>{/if}
      <div class="text">
        <span class="title">썸네일</span>
        <span class="desc">{editing.image ? '공지 목록과 본문 맨 위에 보입니다.' : '넣지 않으면 런처에 제목만 보입니다.'} 16:9 그림이 잘 맞습니다.</span>
      </div>
      {#if editing.image}<button onclick={() => setImage('')}>빼기</button>{/if}
      <label class="pick" title="PNG·JPEG·WebP·GIF, 8MB까지. 공지와 함께 올라갑니다.">
        {editing.image ? '다른 그림' : '그림 고르기'}
        <input type="file" accept="image/png,image/jpeg,image/webp,image/gif" aria-label="썸네일 그림 고르기" onchange={pickThumbnail} />
      </label>
    </div>
    <div class="item-row">
      <div class="text"><span class="desc">이미 넣어 둔 그림이나 링크로 정하기</span></div>
      <select
        aria-label="넣어 둔 그림에서 썸네일 고르기"
        value={editing.image ? (editing.image.kind === 'file' ? editing.image.path : 'link') : ''}
        onchange={(e) => {
          const v = e.currentTarget.value;
          if (v !== 'link') setImage(v);
        }}
      >
        <option value="">없음</option>
        {#each images as img}<option value={img}>{img}</option>{/each}
        {#if editing.image?.kind === 'link'}<option value="link">링크</option>{/if}
      </select>
      <input
        class="mono"
        placeholder="또는 https:// 링크"
        value={editing.image?.kind === 'link' ? editing.image.url : ''}
        onchange={(e) => e.currentTarget.value.trim() && setImage(e.currentTarget.value.trim())}
      />
    </div>
    <label class="item-row toggle">
      <div class="text"><span class="title">맨 위에 고정</span></div>
      <input type="checkbox" class="switch" bind:checked={editing.pinned} />
    </label>
    <div class="row tabs">
      <button class:on={!preview} onclick={() => (preview = false)}>쓰기</button>
      <button class:on={preview} onclick={() => (preview = true)}>미리 보기</button>
      <span class="grow"></span>
      {#if !preview}
        <label class="pick" title="PNG·JPEG·WebP·GIF, 8MB까지. 공지와 함께 올라가요. 런처에서는 가로 436, 세로 280 크기로 보여요.">
          그림 넣기
          <input type="file" accept="image/png,image/jpeg,image/webp,image/gif" onchange={addPicture} />
        </label>
      {/if}
    </div>
    {#if preview}
      <div class="item-row body preview">
        <div class="md" use:pictures onclick={linkClicks} role="presentation">{@html markdown(editing.body || '_본문이 비어 있어요._')}</div>
      </div>
    {:else}
    <div class="item-row body">
      <textarea bind:this={bodyBox} bind:value={editing.body} rows="14" placeholder={'본문 (마크다운)\n\n# 제목\n내용, **굵게**, [링크](https://…), 유튜브 주소 한 줄이면 영상'}></textarea>
    </div>
    {/if}
  </div>
  <div class="row actions">
    {#if editing.id}
      <button class="ghost danger" onclick={() => (confirmDelete = editing!.id)}>삭제</button>
    {/if}
    <span class="grow"></span>
    <button onclick={() => (editing = null)}>취소</button>
    <button class="primary" onclick={save} disabled={app.busy || !editing.title.trim()}>{editing.id ? '저장하고 올리기' : '등록하고 올리기'}</button>
  </div>
  {#if confirmDelete && confirmDelete === editing.id}
    <div class="note danger confirm">
      <span class="grow">이 공지를 지울까요? 런처에서도 사라져요.</span>
      <button onclick={() => (confirmDelete = null)}>취소</button>
      <button class="primary" onclick={() => remove(confirmDelete!)}>삭제</button>
    </div>
  {/if}
{:else}
  <div class="section-title">
    <span class="grow">런처 공지 <span class="count">{items.length}</span></span>
    <button class="primary" onclick={() => ((editing = blank()), (result = null))}>새 공지</button>
  </div>
  <div class="group">
    {#each sorted as n (n.id)}
      <div class="item-row">
        <button class="open" onclick={() => ((editing = $state.snapshot(n) as Notice), (result = null))}>
          {#if n.image?.kind === 'link'}<img class="thumb" src={n.image.url} alt="" />
          {:else if n.image}
            {#await fileImage(p.id, n.image.path)}<span class="thumb blank"></span>{:then url}<img class="thumb" src={url} alt="" />{:catch}<span class="thumb blank"></span>{/await}
          {:else}<span class="thumb blank"></span>{/if}
          <span class="text">
            <span class="title">{n.title}</span>
            <span class="desc">{when(n.publishedAt)}{n.summary ? ` · ${n.summary}` : ''}</span>
          </span>
        </button>
        {#if n.pinned}<span class="chip accent">고정</span>{/if}
        {#if confirmDelete === n.id}
          <button onclick={() => (confirmDelete = null)}>취소</button>
          <button class="primary" onclick={() => remove(n.id)}>삭제</button>
        {:else}
          <button class="icon-btn danger" title="삭제" onclick={() => (confirmDelete = n.id)}>
            <svg viewBox="0 0 12 12" width="11" height="11"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7" stroke="currentColor" stroke-width="1.4" /></svg>
          </button>
        {/if}
      </div>
    {:else}
      <div class="item-row muted">아직 공지가 없어요. 새 공지를 쓰면 런처 홈 오른쪽에 보여요.</div>
    {/each}
  </div>
{/if}

<style>
  .top {
    margin-bottom: 14px;
  }
  .count {
    font-weight: 500;
    opacity: 0.8;
  }
  .when {
    font-weight: 400;
    font-size: 12px;
  }
  .title-input {
    flex: 1;
    width: auto !important;
    font-size: 17px;
    font-weight: 650;
    background: transparent;
    border-color: transparent;
    padding-left: 0;
  }
  .title-input:focus {
    box-shadow: none;
    border-color: transparent;
  }
  .item-row input.wide {
    width: 340px;
  }
  .item-row select {
    width: 150px;
  }
  .toggle {
    cursor: pointer;
  }
  .body {
    padding: 8px;
  }
  .tabs {
    gap: 4px;
  }
  .tabs button {
    padding: 4px 12px;
    border-radius: 99px;
    background: transparent;
  }
  .tabs button.on {
    background: var(--glass-strong, rgba(127, 127, 127, 0.18));
  }
  .pick {
    position: relative;
    overflow: hidden;
    padding: 4px 12px;
    border-radius: 99px;
    background: var(--glass);
    font-size: 13px;
    cursor: pointer;
  }
  .pick:hover {
    background: var(--glass-strong);
  }
  .pick input {
    position: absolute;
    inset: 0;
    opacity: 0;
    cursor: pointer;
  }
  .preview .md {
    width: 100%;
    min-height: 200px;
    line-height: 1.6;
    overflow-wrap: anywhere;
  }
  .preview .md :global(img) {
    max-width: 100%;
    border-radius: 8px;
  }
  .preview .md :global(a) {
    color: var(--accent, #4b7a35);
  }
  .body textarea {
    flex: 1;
    resize: vertical;
    min-height: 260px;
    font-family: var(--mono);
    font-size: 13px;
    line-height: 1.6;
    background: transparent;
    border-color: transparent;
  }
  .body textarea:focus {
    box-shadow: none;
    border-color: transparent;
  }
  .actions {
    margin-top: 12px;
  }
  .confirm {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 10px;
  }
  .open {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 0;
    background: transparent;
    text-align: left;
  }
  .open:hover:not(:disabled) {
    background: transparent;
  }
  .open:hover .title {
    color: var(--accent-ink);
  }
  .open .text {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }
  .thumb {
    width: 64px;
    height: 36px;
    flex: none;
    border-radius: 7px;
    object-fit: cover;
    background: var(--glass);
  }
  .thumb.big {
    width: 160px;
    height: 90px;
    border-radius: 10px;
  }
  .thumb.none {
    display: grid;
    place-items: center;
    padding: 6px;
    border: 1px dashed var(--glass-border);
    background: transparent;
    color: var(--muted);
    font-size: 12.5px;
    text-align: center;
  }
  .thumb.blank {
    background: linear-gradient(135deg, var(--accent-soft), var(--glass));
  }
</style>
