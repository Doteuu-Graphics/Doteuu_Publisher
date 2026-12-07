<script lang="ts">
  import { call, CLIENT, modLoaderOf, SOFTWARE_LABEL, type Project, type SoftwareName } from '../lib/api';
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
  const folderOf = (s: SoftwareName) => (modLoaderOf(s) ? 'mods' : 'plugins');
  /** 모드 서버의 로더 판: 플레이어와 같은 로더면 그 판, 아니면 엔진이 고른다 */
  const loaderVersionOf = (s: SoftwareName) => (p.loader && p.loader.type === modLoaderOf(s) && p.loader.version.trim() ? p.loader.version.trim() : null);
  const count = (target: string) => p.items.reduce((n, i) => n + i.placements.filter((x) => x.target === target).length, 0);

  // 네트워크: 백엔드 더하기·빼기 (프록시는 하나, 백엔드는 하나 이상)
  const isNetwork = $derived(p.targets.some((t) => t.role === 'proxy'));
  const backends = $derived(p.targets.filter((t) => t.role === 'backend'));
  let adding = $state(false);
  let nb = $state({ id: '', name: '', version: '', copyFrom: '' });
  const idOk = $derived(/^[a-z0-9][a-z0-9._-]{0,63}$/.test(nb.id) && !p.targets.some((t) => t.id === nb.id) && nb.id !== CLIENT);

  function startAdd() {
    const first = backends[0];
    nb = { id: '', name: '', version: first?.software.version ?? p.minecraft, copyFrom: first?.id ?? '' };
    adding = true;
  }

  async function addBackend() {
    await app.run(async () => {
      const saved = await call<Project>('targets.add', {
        projectId: p.id,
        id: nb.id,
        name: nb.name.trim() || nb.id,
        software: { name: 'paper', version: nb.version.trim() || p.minecraft },
        copyFrom: nb.copyFrom || undefined,
      });
      app.current = saved;
      adding = false;
      await app.loadList();
    });
  }

  async function removeBackend(id: string, name: string) {
    const n = count(id);
    if (!confirm(`${name} 백엔드를 이 네트워크에서 뺄까요?
이 서버에만 넣은 모드·플러그인${n ? ` (${n}개 배치)` : ''}과 그 한글화도 함께 빠져요. 엔진에서 이 서버와 연결된 배포는 다음 게시부터 받을 것이 없어요.`)) return;
    await app.run(async () => {
      app.current = await call<Project>('targets.remove', { projectId: p.id, targetId: id });
      await app.loadList();
    });
  }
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
    {#if modLoaderOf(t.software.name)}
      <span class="chip">{SOFTWARE_LABEL[t.software.name]} {loaderVersionOf(t.software.name) ?? ''}</span>
    {:else}
      <span class="chip">{SOFTWARE_LABEL[t.software.name] ?? t.software.name} {t.software.version}</span>
    {/if}
    <span class="chip">파일 {count(t.id)}</span>
    <span class="grow"></span>
    <span class="mono id" title="서버 엔진이 이 식별자로 서버와 묶어요">{t.id}</span>
    {#if t.role === 'backend' && backends.length > 1}
      <button class="icon-btn" title="이 백엔드 빼기" disabled={app.busy} onclick={() => removeBackend(t.id, t.name)}>
        <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3" /></svg>
      </button>
    {/if}
  </div>
  <div class="group">
    <div class="item-row">
      <div class="text"><span class="title">이름</span></div>
      <input value={t.name} onchange={(e) => edit((d) => (d.targets[i].name = e.currentTarget.value))} />
    </div>
    {#if modLoaderOf(t.software.name)}
      <div class="item-row">
        <div class="text">
          <span class="title">{SOFTWARE_LABEL[t.software.name]} 판</span>
          <span class="desc">
            {#if loaderVersionOf(t.software.name)}
              플레이어와 같은 판이에요. 설정 탭의 모드 로더 판을 바꾸면 함께 바뀌어요.
            {:else}
              플레이어의 모드 로더가 {SOFTWARE_LABEL[t.software.name]}가 아니라서, 서버 엔진이 이 게임 버전({p.minecraft})의 권하는 판을 써요.
            {/if}
          </span>
        </div>
        <span class="mono">{loaderVersionOf(t.software.name) ?? '권하는 판'}</span>
      </div>
    {:else}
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
    {/if}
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

{#if isNetwork}
  {#if adding}
    <div class="section-title">새 백엔드 <span class="chip">Paper</span></div>
    <div class="group">
      <div class="item-row">
        <div class="text">
          <span class="title">식별자</span>
          <span class="desc">영문 소문자·숫자·- _ . · 엔진이 이 이름으로 서버와 묶어요</span>
        </div>
        <input placeholder="survival" bind:value={nb.id} class:bad={nb.id !== '' && !idOk} />
      </div>
      <div class="item-row">
        <div class="text"><span class="title">이름</span></div>
        <input placeholder="야생" bind:value={nb.name} />
      </div>
      <div class="item-row">
        <div class="text"><span class="title">서버 프로그램 버전</span></div>
        <input bind:value={nb.version} />
      </div>
      <div class="item-row">
        <div class="text">
          <span class="title">처음 구성</span>
          <span class="desc">고른 백엔드의 플러그인·폴더 규칙·한글화를 그대로 가져와요</span>
        </div>
        <select bind:value={nb.copyFrom}>
          <option value="">비어 있게</option>
          {#each backends as b (b.id)}<option value={b.id}>{b.name} 복사</option>{/each}
        </select>
      </div>
      <div class="item-row actions">
        <span class="grow"></span>
        <button disabled={app.busy} onclick={() => (adding = false)}>취소</button>
        <button class="primary" disabled={app.busy || !idOk} onclick={addBackend}>백엔드 추가</button>
      </div>
    </div>
  {:else}
    <div class="group add-group">
      <button class="item-row add" disabled={app.busy} onclick={startAdd}>
        <span class="plus">+</span>
        <span class="text"><span class="title">백엔드 추가</span></span>
      </button>
    </div>
  {/if}
{/if}

<style>
  .bad {
    border-color: var(--danger, #d33);
  }
  .actions {
    gap: 8px;
  }
  .add-group {
    margin-top: 16px;
  }
  button.add {
    width: 100%;
    text-align: left;
    gap: 12px;
  }
  button.add .plus {
    color: var(--muted);
    font-size: 18px;
  }
  button.add .title {
    color: var(--muted);
    font-weight: 500;
  }
  label.item-row {
    cursor: pointer;
  }
  .id {
    font-size: 12px;
    font-weight: 400;
  }
</style>
