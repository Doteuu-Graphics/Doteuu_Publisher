<script lang="ts">
  import { call, hostKind, type Project, type SoftwareName } from '../lib/api';
  import { app } from '../lib/state.svelte';

  let name = $state('');
  let id = $state('');
  let idTouched = $state(false);
  let minecraft = $state('26.3');
  let loader = $state<'none' | 'fabric' | 'quilt' | 'neoforge'>('fabric');
  let loaderVersion = $state('');
  let host = $state('');
  let port = $state('');
  let crossplay = $state(false);
  let bedrockHost = $state('');
  // 비우면 자동: 도트 서버 엔진의 Geyser는 프록시 포트의 다음 번호 (포트가 없으면 Geyser 기본 19132)
  let bedrockPort = $state('');
  const autoBedrockPort = $derived(port.trim() ? String(Number(port) + 1) : '19132');
  let layout = $state<'single' | 'network'>('network');
  let singleSoftware = $state<SoftwareName>('paper');
  let singleVersion = $state('');
  let proxyVersion = $state('3.4.0');
  let backends = $state([
    { id: 'lobby', name: '로비' },
    { id: 'life', name: '생활' },
    { id: 'wild', name: '야생' },
  ]);

  // 이름에서 id 제안 (영문·숫자만 남김)
  $effect(() => {
    if (!idTouched) {
      id = name
        .toLowerCase()
        .replace(/[^a-z0-9._-]+/g, '-')
        .replace(/^-+|-+$/g, '')
        .slice(0, 64);
    }
  });

  // Fabric은 공식 메타데이터에서 최신 안정 로더를 채운다
  let loaderHint = $state('');
  $effect(() => {
    const mc = minecraft.trim();
    if (loader !== 'fabric' || !mc) return;
    const timer = setTimeout(async () => {
      try {
        loaderVersion = await call<string>('loader.latest', { type: 'fabric', minecraft: mc });
        loaderHint = '최신 안정 버전이에요.';
      } catch (e) {
        loaderHint = (e as Error).message;
      }
    }, 400);
    return () => clearTimeout(timer);
  });

  const softwareChoices: { value: SoftwareName; label: string }[] = [
    { value: 'paper', label: 'Paper (플러그인)' },
    { value: 'purpur', label: 'Purpur (플러그인)' },
    { value: 'fabric', label: 'Fabric (서버 모드)' },
    { value: 'vanilla', label: '바닐라' },
  ];

  async function create() {
    const portNum = port.trim() ? Number(port) : undefined;
    const req = {
      id,
      name: name.trim(),
      minecraft: minecraft.trim(),
      loader: loader === 'none' ? null : { type: loader, version: loaderVersion.trim() },
      address: { host: host.trim(), port: portNum },
      bedrock: crossplay ? { host: (bedrockHost || host).trim(), port: Number(bedrockPort) || Number(autoBedrockPort) } : null,
      layout:
        layout === 'single'
          ? { kind: 'single', software: { name: singleSoftware, version: (singleVersion || minecraft).trim() } }
          : {
              kind: 'network',
              proxyVersion: proxyVersion.trim(),
              backends: backends.map((b) => ({ id: b.id.trim(), name: b.name.trim(), software: { name: 'paper', version: minecraft.trim() } })),
            },
    };
    const p = await app.run(() => call<Project>('projects.create', req));
    if (p) {
      await app.loadList();
      await app.open(p.id);
    }
  }
</script>

<div class="wrap">
  <h1>새 서버 만들기</h1>
  <p class="muted">런처 서버 목록에 보일 서버 하나를 만들어요. 네트워크는 Velocity 프록시와 Paper 서버 여러 개로 이루어져요.</p>
  <p class="muted small">다른 PC에서 만들었거나 퍼블리셔를 다시 설치했다면, 오른쪽 위 <strong>계정 → 배포 저장소 → 프로젝트 보기 → 가져오기</strong>로 이어서 쓸 수 있어요.</p>

  <div class="card grid">
    <label class="field"><span>이름</span><input bind:value={name} placeholder="도트 네트워크" /></label>
    <label class="field">
      <span>식별자 (영문·숫자, 바꾸지 않는 값)</span>
      <input bind:value={id} oninput={() => (idTouched = true)} placeholder="dot-network" class="mono" />
    </label>
    <label class="field"><span>마인크래프트 버전</span><input bind:value={minecraft} /></label>
    <label class="field">
      <span>클라이언트 모드 로더</span>
      <select bind:value={loader}>
        <option value="fabric">Fabric</option>
        <option value="quilt">Quilt</option>
        <option value="neoforge">NeoForge</option>
        <option value="none">없음 (바닐라)</option>
      </select>
    </label>
    {#if loader !== 'none'}
      <label class="field">
        <span>로더 버전</span><input bind:value={loaderVersion} placeholder="0.20.1" />
        {#if loaderHint}<small>{loaderHint}</small>{/if}
      </label>
    {/if}
  </div>

  <div class="card grid">
    <label class="field"><span>접속 주소</span><input bind:value={host} placeholder="play.example.com" /></label>
    <label class="field"><span>포트 (비우면 25565)</span><input bind:value={port} inputmode="numeric" /></label>
    {#if host.trim() && hostKind(host) === 'unreachable'}
      <div class="note danger check">집 안·이 PC에서만 닿는 주소예요. 바깥 플레이어는 접속할 수 없어요.</div>
    {:else if host.trim() && hostKind(host) === 'publicIp'}
      <div class="note warn check">IP 주소는 공개 배포 파일에 그대로 올라가요. 집 공유기 주소라면 도메인을 쓰는 걸 권해요. (게시할 때 한 번 더 확인해요)</div>
    {/if}
    <label class="row check"><input type="checkbox" bind:checked={crossplay} /> 베드락으로도 들어올 수 있어요 (Geyser)</label>
    {#if crossplay}
      <label class="field"><span>베드락 주소 (비우면 같은 주소)</span><input bind:value={bedrockHost} /></label>
      <label class="field">
        <span>베드락 포트 (비우면 {autoBedrockPort})</span><input bind:value={bedrockPort} inputmode="numeric" placeholder={autoBedrockPort} />
        <small>도트 서버 엔진의 네트워크는 프록시 포트 다음 번호예요.</small>
      </label>
    {/if}
  </div>

  <div class="card">
    <div class="row tabs">
      <button class:primary={layout === 'network'} onclick={() => (layout = 'network')}>네트워크 (프록시 + 서버 여럿)</button>
      <button class:primary={layout === 'single'} onclick={() => (layout = 'single')}>서버 하나</button>
    </div>
    {#if layout === 'single'}
      <div class="grid">
        <label class="field">
          <span>서버 프로그램</span>
          <select bind:value={singleSoftware}>
            {#each softwareChoices as c}<option value={c.value}>{c.label}</option>{/each}
          </select>
        </label>
        <label class="field"><span>버전 (비우면 게임 버전)</span><input bind:value={singleVersion} /></label>
      </div>
    {:else}
      <div class="grid">
        <label class="field"><span>Velocity 버전</span><input bind:value={proxyVersion} /></label>
      </div>
      <h3 class="sub">Paper 서버</h3>
      {#each backends as b, i}
        <div class="row backend">
          <input bind:value={b.name} placeholder="이름" />
          <input bind:value={b.id} placeholder="식별자" class="mono" />
          <button class="ghost danger" onclick={() => backends.splice(i, 1)} disabled={backends.length <= 1}>빼기</button>
        </div>
      {/each}
      <button class="ghost" onclick={() => backends.push({ id: `server${backends.length + 1}`, name: `서버 ${backends.length + 1}` })}>+ 서버 더하기</button>
    {/if}
  </div>

  <div class="row">
    <button class="primary" onclick={create} disabled={app.busy || !name.trim() || !id || !host.trim() || (loader !== 'none' && !loaderVersion.trim())}>만들기</button>
    {#if app.projects.length > 0}<button onclick={() => (app.creating = false)}>취소</button>{/if}
  </div>
</div>

<style>
  .wrap {
    max-width: 760px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 14px;
  }
  .check {
    grid-column: 1 / -1;
    font-size: 14px;
  }
  .tabs {
    margin-bottom: 14px;
  }
  .sub {
    margin: 16px 0 8px;
  }
  .backend {
    margin-bottom: 8px;
  }
  .backend input {
    flex: 1;
  }
</style>
