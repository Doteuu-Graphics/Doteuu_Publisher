<script lang="ts">
  import { hostKind, type Project } from '../lib/api';
  import { app } from '../lib/state.svelte';
  import LauncherLook from './LauncherLook.svelte';

  const p = $derived(app.current!);

  function edit(f: (d: Project) => void) {
    const d = $state.snapshot(p) as Project;
    f(d);
    app.save(d);
  }

  const num = (s: string) => (s.trim() ? Number(s) : undefined);
  let newGroup = $state('');

  const kind = $derived(
    hostKind(p.address.host) === 'unreachable' || (p.bedrock && hostKind(p.bedrock.host) === 'unreachable')
      ? 'unreachable'
      : hostKind(p.address.host) === 'publicIp' || (p.bedrock && hostKind(p.bedrock.host) === 'publicIp')
        ? 'publicIp'
        : 'name',
  );
</script>

<div class="section-title"><span class="grow">기본</span><span class="mono id" title="식별자">{p.id}</span></div>
<div class="group">
  <div class="item-row">
    <div class="text"><span class="title">이름</span></div>
    <input value={p.name} onchange={(e) => edit((d) => (d.name = e.currentTarget.value.trim()))} />
  </div>
  <div class="item-row">
    <div class="text"><span class="title">설명</span><span class="desc">런처에 보여요</span></div>
    <input class="wide" value={p.description ?? ''} onchange={(e) => edit((d) => (d.description = e.currentTarget.value.trim()))} />
  </div>
  <div class="item-row">
    <div class="text"><span class="title">배포 버전</span></div>
    <input value={p.version} onchange={(e) => edit((d) => (d.version = e.currentTarget.value.trim()))} />
  </div>
  <div class="item-row">
    <div class="text"><span class="title">마인크래프트</span></div>
    <input value={p.minecraft} onchange={(e) => edit((d) => (d.minecraft = e.currentTarget.value.trim()))} />
  </div>
  {#if p.loader}
    <div class="item-row">
      <div class="text"><span class="title">{p.loader.type} 로더</span></div>
      <input value={p.loader.version} onchange={(e) => edit((d) => (d.loader!.version = e.currentTarget.value.trim()))} />
    </div>
  {/if}
</div>

<div class="section-title">접속</div>
<div class="group">
  <div class="item-row">
    <div class="text"><span class="title">자바 주소</span></div>
    <input value={p.address.host} onchange={(e) => edit((d) => (d.address.host = e.currentTarget.value.trim()))} />
    <input class="port" placeholder="25565" value={p.address.port ?? ''} onchange={(e) => edit((d) => (d.address.port = num(e.currentTarget.value)))} />
  </div>
  {#if p.bedrock}
    <div class="item-row">
      <div class="text"><span class="title">베드락 주소</span></div>
      <input value={p.bedrock.host} onchange={(e) => edit((d) => (d.bedrock!.host = e.currentTarget.value.trim()))} />
      <input class="port" placeholder="19132" value={p.bedrock.port ?? ''} onchange={(e) => edit((d) => (d.bedrock!.port = num(e.currentTarget.value)))} />
    </div>
  {/if}
</div>
{#if kind === 'unreachable'}
  <div class="note danger gap">이 PC나 집 안에서만 닿는 주소예요. 도메인이나 외부 주소를 적으세요.</div>
{:else if kind === 'publicIp'}
  <div
    class="note warn gap"
    title="IP는 공개 배포 파일에 그대로 올라가고, GitHub에 올리면 나중에 바꿔도 기록에 남아요. 도메인(예: play.내도메인.com)을 쓰면 IP가 바뀌어도 다시 게시할 필요가 없어요."
  >
    <label class="row">
      <input type="checkbox" checked={!!p.allowIpAddress} onchange={(e) => edit((d) => (d.allowIpAddress = e.currentTarget.checked || undefined))} />
      <span>IP 주소가 공개돼요. 도메인을 권해요 — 그래도 이 IP를 쓸게요</span>
    </label>
  </div>
{/if}

<label class="row gap" title="런처가 동기화할 때 플레이어 게임의 멀티플레이 목록 맨 위에 이 서버를 넣어요. 플레이어가 직접 넣은 서버는 그대로 둬요.">
  <input type="checkbox" checked={!p.noServerList} onchange={(e) => edit((d) => (d.noServerList = !e.currentTarget.checked || undefined))} />
  <span>플레이어의 멀티플레이 목록에 이 서버 넣기 (자바)</span>
</label>

<LauncherLook />

<div class="section-title" title="플레이어가 런처에서 켜고 끌 수 있는 묶음이에요 (예: 쉐이더)">선택 설치 묶음</div>
<div class="group">
  {#each p.groups as g, i (g.id)}
    <div class="item-row">
      <input class="name" value={g.name} onchange={(e) => edit((d) => (d.groups[i].name = e.currentTarget.value))} />
      <input class="grow-input" value={g.description ?? ''} placeholder="설명" onchange={(e) => edit((d) => (d.groups[i].description = e.currentTarget.value))} />
      <input
        type="checkbox"
        class="switch"
        title="처음부터 켜기"
        checked={g.default}
        onchange={(e) => edit((d) => (d.groups[i].default = e.currentTarget.checked))}
      />
      <button
        class="icon-btn danger"
        disabled={p.items.some((it) => it.placements.some((x) => x.group === g.id))}
        title="빼기 (쓰는 항목이 있으면 뺄 수 없어요)"
        onclick={() => edit((d) => d.groups.splice(i, 1))}
      >
        <svg viewBox="0 0 12 12" width="11" height="11"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7" stroke="currentColor" stroke-width="1.4" /></svg>
      </button>
    </div>
  {/each}
  <div class="item-row">
    <input class="mono grow-input" bind:value={newGroup} placeholder="새 묶음 식별자 (예: shaders)" />
    <button
      disabled={!newGroup.trim()}
      onclick={() => {
        const id = newGroup.trim();
        edit((d) => d.groups.push({ id, name: id, default: false }));
        newGroup = '';
      }}>더하기</button
    >
  </div>
</div>

<style>
  .id,
  .item-row input.wide {
    width: 320px;
  }
  .item-row input.port {
    width: 90px;
  }
  .item-row input.name {
    width: 160px;
  }
  .item-row input.grow-input {
    flex: 1;
    width: auto;
  }
  .gap {
    margin-top: 8px;
  }
</style>
