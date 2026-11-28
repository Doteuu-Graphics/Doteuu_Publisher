<script lang="ts">
  import type { Project } from '../lib/api';
  import { app } from '../lib/state.svelte';

  const p = $derived(app.current!);

  function edit(f: (d: Project) => void) {
    const d = $state.snapshot(p) as Project;
    f(d);
    app.save(d);
  }

  const num = (s: string) => (s.trim() ? Number(s) : undefined);
  let newGroup = $state('');
</script>

<section class="card grid">
  <label class="field"><span>이름</span><input value={p.name} onchange={(e) => edit((d) => (d.name = e.currentTarget.value.trim()))} /></label>
  <label class="field"><span>식별자</span><input class="mono" value={p.id} disabled /></label>
  <label class="field wide">
    <span>설명 (런처에 보여요)</span>
    <input value={p.description ?? ''} onchange={(e) => edit((d) => (d.description = e.currentTarget.value.trim()))} />
  </label>
  <label class="field">
    <span>배포 버전 (게시할 때 명세에 적혀요)</span>
    <input value={p.version} onchange={(e) => edit((d) => (d.version = e.currentTarget.value.trim()))} />
  </label>
  <label class="field">
    <span>마인크래프트 버전</span>
    <input value={p.minecraft} onchange={(e) => edit((d) => (d.minecraft = e.currentTarget.value.trim()))} />
  </label>
  {#if p.loader}
    <label class="field">
      <span>{p.loader.type} 로더 버전</span>
      <input value={p.loader.version} onchange={(e) => edit((d) => (d.loader!.version = e.currentTarget.value.trim()))} />
    </label>
  {/if}
</section>

<section class="card grid">
  <label class="field">
    <span>접속 주소</span>
    <input value={p.address.host} onchange={(e) => edit((d) => (d.address.host = e.currentTarget.value.trim()))} />
  </label>
  <label class="field">
    <span>포트</span>
    <input value={p.address.port ?? ''} onchange={(e) => edit((d) => (d.address.port = num(e.currentTarget.value)))} />
  </label>
  {#if p.bedrock}
    <label class="field">
      <span>베드락 주소</span>
      <input value={p.bedrock.host} onchange={(e) => edit((d) => (d.bedrock!.host = e.currentTarget.value.trim()))} />
    </label>
    <label class="field">
      <span>베드락 포트</span>
      <input value={p.bedrock.port ?? ''} onchange={(e) => edit((d) => (d.bedrock!.port = num(e.currentTarget.value)))} />
    </label>
  {/if}
  <label class="field wide">
    <span>배포 폴더 (프로젝트 폴더 기준 상대 경로 또는 절대 경로)</span>
    <input class="mono" value={p.publishDir} onchange={(e) => edit((d) => (d.publishDir = e.currentTarget.value.trim()))} />
  </label>
</section>

<section class="card">
  <h3>선택 설치 묶음</h3>
  <p class="muted small">플레이어가 런처에서 켜고 끌 수 있는 묶음이에요 (예: 쉐이더).</p>
  {#each p.groups as g, i (g.id)}
    <div class="row group">
      <input value={g.name} onchange={(e) => edit((d) => (d.groups[i].name = e.currentTarget.value))} />
      <input
        class="grow"
        value={g.description ?? ''}
        placeholder="설명"
        onchange={(e) => edit((d) => (d.groups[i].description = e.currentTarget.value))}
      />
      <label class="row small">
        <input type="checkbox" checked={g.default} onchange={(e) => edit((d) => (d.groups[i].default = e.currentTarget.checked))} /> 처음부터
        켜기
      </label>
      <button
        class="ghost danger"
        disabled={p.items.some((it) => it.placements.some((x) => x.group === g.id))}
        title="쓰는 항목이 있으면 뺄 수 없어요"
        onclick={() => edit((d) => d.groups.splice(i, 1))}>빼기</button
      >
    </div>
  {/each}
  <div class="row">
    <input class="mono" bind:value={newGroup} placeholder="새 묶음 식별자 (예: hd-textures)" />
    <button
      disabled={!newGroup.trim()}
      onclick={() => {
        const id = newGroup.trim();
        edit((d) => d.groups.push({ id, name: id, default: false }));
        newGroup = '';
      }}>더하기</button
    >
  </div>
</section>

<style>
  section {
    margin-bottom: 12px;
  }
  .grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
  }
  .wide {
    grid-column: 1 / -1;
  }
  .group {
    margin: 8px 0;
  }
  p {
    margin: 4px 0 10px;
  }
</style>
