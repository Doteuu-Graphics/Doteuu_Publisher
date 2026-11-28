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

<section class="card">
  <div class="row">
    <h2 class="grow">클라이언트 (플레이어 PC)</h2>
    <span class="chip accent">파일 {count(CLIENT)}개</span>
  </div>
  <label class="row check">
    <input
      type="checkbox"
      checked={p.clientManaged.includes('mods')}
      onchange={(e) => edit((d) => (d.clientManaged = toggleManaged(d.clientManaged, 'mods', e.currentTarget.checked)))}
    />
    <span>
      <strong>mods 폴더를 서버와 똑같이 맞추기</strong>
      <span class="muted small">플레이어가 직접 넣은 모드는 런처가 보관 폴더로 옮겨요(지우지 않아요).</span>
    </span>
  </label>
</section>

{#each p.targets as t, i (t.id)}
  <section class="card">
    <div class="row">
      <h2 class="grow">{t.name}</h2>
      <span class="chip">{roleLabel[t.role]}</span>
      <span class="chip">{t.software.name} {t.software.version}</span>
      <span class="chip accent">파일 {count(t.id)}개</span>
    </div>
    <div class="grid">
      <label class="field">
        <span>이름</span>
        <input value={t.name} onchange={(e) => edit((d) => (d.targets[i].name = e.currentTarget.value))} />
      </label>
      <label class="field">
        <span>식별자 (서버 엔진이 이 값으로 인스턴스와 묶어요)</span>
        <input class="mono" value={t.id} disabled />
      </label>
      <label class="field">
        <span>서버 프로그램 버전</span>
        <input value={t.software.version} onchange={(e) => edit((d) => (d.targets[i].software.version = e.currentTarget.value.trim()))} />
      </label>
      <label class="field">
        <span>빌드 (비우면 최신 안정)</span>
        <input
          value={t.software.build ?? ''}
          onchange={(e) => edit((d) => (d.targets[i].software.build = e.currentTarget.value.trim() || undefined))}
        />
      </label>
    </div>
    <label class="row check">
      <input
        type="checkbox"
        checked={(t.managed ?? []).includes(folderOf(t.software.name))}
        onchange={(e) => edit((d) => (d.targets[i].managed = toggleManaged(d.targets[i].managed, folderOf(t.software.name), e.currentTarget.checked)))}
      />
      <span>
        <strong>{folderOf(t.software.name)} 폴더를 명세와 똑같이 맞추기</strong>
        <span class="muted small">
          켜면 명세에 없는 파일을 서버 엔진이 치워요. 엔진의 네트워크 템플릿이 넣은 Geyser·Floodgate도 치워지니, 켜기 전에 그 둘을
          여기에 넣으세요.
        </span>
      </span>
    </label>
  </section>
{/each}

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: 12px;
    margin-bottom: 12px;
  }
  .grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
  }
  .check {
    align-items: flex-start;
  }
  .check span {
    display: flex;
    flex-direction: column;
  }
</style>
