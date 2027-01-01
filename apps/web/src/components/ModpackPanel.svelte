<script lang="ts">
  // 서버에 든 모드팩: 요약, 파일마다 넣을 곳, 버전 바꾸기, 빼기.
  import { call, formatSize, openUrl, PACK_KINDS, type ModpackSummary, type PackSideName, type Project } from '../lib/api';
  import { app } from '../lib/state.svelte';

  let { onchangeversion, onchanged }: { onchangeversion: () => void; onchanged: () => void } = $props();
  const p = $derived(app.current!);
  const pack = $derived(p.modpack!);

  interface PackFile {
    key: string;
    path: string;
    size: number;
    name?: string | null;
    version?: string | null;
    side: PackSideName;
    packSide: PackSideName;
    /** 직접 넣은 같은 모드가 대신한다 */
    replaced: boolean;
  }
  let files = $state<PackFile[] | null>([]);
  let summary = $state<ModpackSummary | null>(null);
  let open = $state(false);
  let query = $state('');
  let kind = $state('mods');
  let newer = $state<string | null>(null);
  let removing = $state(false);

  async function load() {
    const r = await app.run(() => call<{ files: PackFile[] | null; summary: ModpackSummary | null }>('modpack.files', { projectId: p.id }));
    if (!r) return;
    files = r.files;
    summary = r.summary;
  }
  $effect(() => {
    void [p.id, pack.versionId, p.items.length, JSON.stringify(pack.choices)];
    load();
  });
  // 새 버전이 나왔는지 (정식만)
  $effect(() => {
    const [id, now] = [pack.projectId, pack.versionId];
    newer = null;
    call<{ id: string; version_number: string; version_type: string }[]>('modrinth.versionList', { modrinthId: id, loaders: [], gameVersions: [] })
      .then((list) => {
        const latest = list.find((v) => v.version_type === 'release');
        if (latest && latest.id !== now && id === p.modpack?.projectId) newer = latest.version_number;
      })
      .catch(() => {});
  });

  const top = (f: PackFile) => {
    const t = f.path.includes('/') ? f.path.split('/')[0] : '';
    return t in PACK_KINDS && t !== 'other' ? t : 'other';
  };
  const kinds = $derived([...new Set((files ?? []).map(top))].sort((a, b) => Object.keys(PACK_KINDS).indexOf(a) - Object.keys(PACK_KINDS).indexOf(b)));
  const MAX = 300;
  const matching = $derived(
    (files ?? []).filter((f) => top(f) === kind && (!query.trim() || `${f.name ?? ''} ${f.path}`.toLowerCase().includes(query.trim().toLowerCase()))),
  );
  const SIDES: { id: PackSideName; label: string }[] = [
    { id: 'both', label: '플레이어 · 서버' },
    { id: 'client', label: '플레이어만' },
    { id: 'server', label: '서버만' },
    { id: 'none', label: '넣지 않음' },
  ];

  async function choose(f: PackFile, side: PackSideName) {
    const r = await app.run(() => call<{ project: Project; summary: ModpackSummary }>('modpack.choose', { projectId: p.id, key: f.key, side }));
    if (!r) return load();
    app.replace(r.project);
    summary = r.summary;
    files = (files ?? []).map((x) => (x.key === f.key ? { ...x, side } : x));
    onchanged();
  }
  async function reread() {
    const r = await app.run(() => call<{ project: Project }>('modpack.put', { projectId: p.id, modrinthId: pack.projectId, versionId: pack.versionId }));
    if (r) {
      app.replace(r.project);
      await load();
    }
  }
  async function remove() {
    const r = await app.run(() => call<{ project: Project }>('modpack.remove', { projectId: p.id }));
    if (r) {
      app.replace(r.project);
      onchanged();
    }
  }
</script>

<div class="section-title">모드팩</div>
<div class="rows">
  <div class="item-row">
    <div class="text">
      <span class="title">{pack.name} <span class="mono muted small">{pack.versionNumber}</span></span>
      <span class="desc">
        {#if summary}플레이어 {formatSize(summary.client.size)} · 서버 {formatSize(summary.server.size)} · 게임 {summary.minecraft}{:else if files === null}파일 목록이 이 PC에 없어요.{:else}불러오는 중…{/if}
      </span>
    </div>
    {#if newer}<span class="chip accent">새 버전 {newer}</span>{/if}
    {#if files === null}<button class="primary" onclick={reread} disabled={app.busy}>다시 읽기</button>{/if}
    <button class:primary={newer !== null} onclick={onchangeversion} disabled={app.busy}>버전 바꾸기</button>
    {#if files?.length}<button class="ghost" onclick={() => (open = !open)}>{open ? '접기' : '파일 보기'}</button>{/if}
  </div>
  {#if open && files}
    <div class="files">
      <div class="row">
        <div class="seg">
          {#each kinds as k}<button class:on={kind === k} onclick={() => (kind = k)}>{PACK_KINDS[k]}</button>{/each}
        </div>
        <input class="grow" bind:value={query} placeholder="이름으로 찾기" />
      </div>
      <div class="list">
        {#each matching.slice(0, MAX) as f (f.path + f.packSide)}
          <div class="file" class:off={f.side === 'none' || f.replaced}>
            <div class="text">
              <span class="title">{f.name ?? f.path.split('/').slice(1).join('/')}</span>
              <span class="desc mono">{f.version ?? ''}{f.version ? ' · ' : ''}{formatSize(f.size)}{f.replaced ? ' · 직접 넣은 것을 대신 써요' : ''}</span>
            </div>
            <select value={f.side} disabled={app.busy} class:changed={f.side !== f.packSide} onchange={(e) => choose(f, e.currentTarget.value as PackSideName)}>
              {#each SIDES as s}<option value={s.id}>{s.label}{s.id === f.packSide ? ' (기본)' : ''}</option>{/each}
            </select>
          </div>
        {:else}
          <div class="empty">찾은 파일이 없어요.</div>
        {/each}
        {#if matching.length > MAX}<div class="muted small more">{(matching.length - MAX).toLocaleString()}개가 더 있어요. 이름으로 찾아 좁혀 보세요.</div>{/if}
      </div>
      <div class="row">
        <button class="ghost" onclick={() => openUrl(`https://modrinth.com/modpack/${pack.slug}`)}>Modrinth</button>
        <span class="grow"></span>
        {#if removing}
          <span class="small">모드팩의 파일이 모두 빠져요. 직접 넣은 것은 남아요.</span>
          <button onclick={() => (removing = false)}>그만두기</button>
          <button class="danger" onclick={remove} disabled={app.busy}>빼기</button>
        {:else}
          <button class="ghost danger" onclick={() => (removing = true)}>모드팩 빼기</button>
        {/if}
      </div>
    </div>
  {/if}
</div>

<style>
  .files {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px 14px;
  }
  .list {
    max-height: 420px;
    overflow: auto;
  }
  .file {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 6px 4px;
    border-top: 1px solid var(--separator);
  }
  .file:first-child {
    border-top: 0;
  }
  .file .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .file .title,
  .file .desc {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .file .desc {
    color: var(--muted);
    font-size: 12px;
  }
  .file.off .title {
    opacity: 0.5;
  }
  select {
    width: 210px;
    flex: none;
  }
  select.changed {
    border-color: var(--accent);
  }
  .more {
    padding: 8px 4px;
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
    padding: 4px 10px;
    font-size: 13px;
    color: var(--muted);
  }
  .seg button.on {
    background: var(--glass-strong);
    color: var(--text);
    font-weight: 600;
  }
</style>
