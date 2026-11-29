<script lang="ts">
  import { CLIENT, type Project, type SoftwareName } from '../lib/api';
  import { app } from '../lib/state.svelte';

  const p = $derived(app.current!);

  function edit(f: (d: Project) => void) {
    const d = $state.snapshot(p) as Project;
    f(d);
    app.save(d);
  }

  function toggleManaged(list: string[] | undefined, dir: string, on: boolean): string[] {
    const set = new Set(list ?? []);
    if (on) set.add(dir);
    else set.delete(dir);
    return [...set];
  }

  const roleLabel = { single: '서버', proxy: '프록시', backend: '백엔드' } as const;
  const folderOf = (s: SoftwareName) => (s === 'fabric' ? 'mods' : 'plugins');
  const count = (target: string) => p.items.reduce((n, i) => n + i.placements.filter((x) => x.target === target).length, 0);
</script>

<div class="section-title">클라이언트 <span class="chip">파일 {count(CLIENT)}</span></div>
<div class="group">
  <label class="item-row">
    <div class="text">
      <span class="title">mods 폴더를 똑같이 맞추기</span>
      <span class="desc">플레이어가 직접 넣은 모드는 보관 폴더로 옮겨요</span>
    </div>
    <input
      type="checkbox"
      class="switch"
      checked={p.clientManaged.includes('mods')}
      onchange={(e) => edit((d) => (d.clientManaged = toggleManaged(d.clientManaged, 'mods', e.currentTarget.checked)))}
    />
  </label>
</div>

{#each p.targets as t, i (t.id)}
  <div class="section-title">
    {t.name}
    {#if roleLabel[t.role] !== t.name}<span class="chip">{roleLabel[t.role]}</span>{/if}
    <span class="chip">{t.software.name} {t.software.version}</span>
    <span class="chip">파일 {count(t.id)}</span>
    <span class="grow"></span>
    <span class="mono id" title="서버 엔진이 이 식별자로 서버와 묶어요">{t.id}</span>
  </div>
  <div class="group">
    <div class="item-row">
      <div class="text"><span class="title">이름</span></div>
      <input value={t.name} onchange={(e) => edit((d) => (d.targets[i].name = e.currentTarget.value))} />
    </div>
    <div class="item-row">
      <div class="text"><span class="title">서버 프로그램 버전</span></div>
      <input value={t.software.version} onchange={(e) => edit((d) => (d.targets[i].software.version = e.currentTarget.value.trim()))} />
    </div>
    <div class="item-row">
      <div class="text"><span class="title">빌드</span></div>
      <input
        placeholder="최신 안정"
        value={t.software.build ?? ''}
        onchange={(e) => edit((d) => (d.targets[i].software.build = e.currentTarget.value.trim() || undefined))}
      />
    </div>
    <label
      class="item-row"
      title="엔진의 네트워크 템플릿이 넣은 Geyser·Floodgate도 치워지니, 켜기 전에 그 둘을 모드·플러그인에 넣으세요."
    >
      <div class="text">
        <span class="title">{folderOf(t.software.name)} 폴더를 똑같이 맞추기</span>
        <span class="desc">명세에 없는 파일은 서버 엔진이 치워요</span>
      </div>
      <input
        type="checkbox"
        class="switch"
        checked={(t.managed ?? []).includes(folderOf(t.software.name))}
        onchange={(e) =>
          edit((d) => (d.targets[i].managed = toggleManaged(d.targets[i].managed, folderOf(t.software.name), e.currentTarget.checked)))}
      />
    </label>
  </div>
{/each}

<style>
  label.item-row {
    cursor: pointer;
  }
  .id {
    font-size: 12px;
    font-weight: 400;
  }
</style>
