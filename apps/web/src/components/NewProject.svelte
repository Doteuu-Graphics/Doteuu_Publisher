<script lang="ts">
  import { call, hostKind, modLoaderOf, SOFTWARE_LABEL, type Project, type SoftwareName } from '../lib/api';
  import { app } from '../lib/state.svelte';
  import ModpackPicker from './ModpackPicker.svelte';

  // 모드팩으로 만들기: 게임·로더 버전과 구성은 모드팩을 따른다
  let packing = $state(false);
  async function createFromPack(modrinthId: string, versionId: string) {
    const r = await call<{ project: Project }>('modpack.create', {
      distId: app.dist!.id,
      id,
      name: name.trim(),
      address: { host: host.trim(), port: port.trim() ? Number(port) : undefined },
      modrinthId,
      versionId,
    });
    await app.loadList();
    await app.open(r.project.id);
  }

  let name = $state('');
  let id = $state('');
  let idTouched = $state(false);
  let minecraft = $state('26.3');
  let loader = $state<'none' | 'fabric' | 'quilt' | 'neoforge' | 'forge'>('fabric');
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

  // Fabric·NeoForge·Forge는 공식 배포처에서 권하는 판을 채운다 (Quilt는 직접 입력)
  let loaderHint = $state('');
  $effect(() => {
    const mc = minecraft.trim();
    const kind = loader;
    if (!['fabric', 'neoforge', 'forge'].includes(kind) || !mc) {
      loaderHint = '';
      return;
    }
    const timer = setTimeout(async () => {
      try {
        loaderVersion = await call<string>('loader.latest', { type: kind, minecraft: mc });
        loaderHint = kind === 'forge' ? '권하는 판' : '최신 안정 판';
      } catch (e) {
        loaderHint = (e as Error).message;
      }
    }, 400);
    return () => clearTimeout(timer);
  });

  /** 모드 서버를 고르면 플레이어의 모드 로더도 같은 것으로 맞춘다 (나중에 바꿀 수 있음) */
  function pickSoftware(s: SoftwareName) {
    singleSoftware = s;
    const l = modLoaderOf(s);
    if (l && loader !== l) loader = l;
  }
  const serverLoader = $derived(layout === 'single' ? modLoaderOf(singleSoftware) : null);
  const loaderMismatch = $derived(serverLoader !== null && loader !== 'none' && loader !== serverLoader);

  const softwareChoices: { value: SoftwareName; label: string }[] = [
    { value: 'paper', label: 'Paper (플러그인)' },
    { value: 'purpur', label: 'Purpur (플러그인)' },
    { value: 'fabric', label: 'Fabric (서버 모드)' },
    { value: 'neoforge', label: 'NeoForge (서버 모드)' },
    { value: 'forge', label: 'Forge (서버 모드, 1.17 이상)' },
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
    const p = await app.run(() => call<Project>('projects.create', { ...req, distId: app.dist!.id }));
    if (p) {
      await app.loadList();
      await app.open(p.id);
    }
  }
</script>

<div class="wrap">
  <h1>서버 추가</h1>
  <p class="lead muted">{app.dist?.name} 프로젝트의 런처 서버 목록에 들어가요.</p>

{#snippet hostNote()}
  {#if host.trim() && hostKind(host) === 'unreachable'}
    <div class="note danger gap">이 PC나 집 안에서만 닿는 주소예요. 바깥 플레이어는 접속할 수 없어요.</div>
  {:else if host.trim() && hostKind(host) === 'publicIp'}
    <div class="note warn gap">IP 주소는 공개 배포 파일에 그대로 올라가요. 도메인을 권해요.</div>
  {/if}
{/snippet}

{#if packing}
  <ModpackPicker action="이 모드팩으로 만들기" ready={!!name.trim() && !!id && !!host.trim()} onpick={createFromPack} onclose={() => (packing = false)}>
    {#snippet children(s)}
      <div class="group">
        <div class="item-row">
          <div class="text"><span class="title">서버 이름</span><span class="desc">런처의 서버 목록에 보여요</span></div>
          <input bind:value={name} placeholder="친구들 서버" />
        </div>
        <div class="item-row">
          <div class="text"><span class="title">식별자</span><span class="desc">영문·숫자, 나중에 바꾸지 않아요</span></div>
          <input bind:value={id} oninput={() => (idTouched = true)} placeholder={s.slug} class="mono" />
        </div>
        <div class="item-row">
          <div class="text"><span class="title">접속 주소</span></div>
          <input bind:value={host} placeholder="play.example.com" />
          <input class="port" bind:value={port} inputmode="numeric" placeholder="25565" />
        </div>
      </div>
      {@render hostNote()}
    {/snippet}
  </ModpackPicker>
{:else}
  <button class="item-row pack" onclick={() => (packing = true)}>
    <div class="text">
      <span class="title">Modrinth 모드팩으로 만들기</span>
      <span class="desc">모드팩을 고르면 서버용 파일과 플레이어용 파일을 알아서 나눠 넣어요.</span>
    </div>
    <span class="chip accent">간편</span>
  </button>

  <div class="section-title">기본</div>
  <div class="group">
    <div class="item-row">
      <div class="text"><span class="title">이름</span></div>
      <input bind:value={name} placeholder="도트 네트워크" />
    </div>
    <div class="item-row">
      <div class="text"><span class="title">식별자</span><span class="desc">영문·숫자, 나중에 바꾸지 않아요</span></div>
      <input bind:value={id} oninput={() => (idTouched = true)} placeholder="dot-network" class="mono" />
    </div>
    <div class="item-row">
      <div class="text"><span class="title">마인크래프트</span></div>
      <input bind:value={minecraft} />
    </div>
    <div class="item-row">
      <div class="text">
        <span class="title">모드 로더</span>
        {#if loader !== 'none' && loaderHint}<span class="desc">{loaderHint}</span>{/if}
      </div>
      <select class="narrow" bind:value={loader}>
        <option value="fabric">Fabric</option>
        <option value="quilt">Quilt</option>
        <option value="neoforge">NeoForge</option>
        <option value="forge">Forge</option>
        <option value="none">없음 (바닐라)</option>
      </select>
      {#if loader !== 'none'}<input class="narrow" bind:value={loaderVersion} placeholder="0.20.1" />{/if}
    </div>
  </div>

  <div class="section-title">접속</div>
  <div class="group">
    <div class="item-row">
      <div class="text"><span class="title">주소</span></div>
      <input bind:value={host} placeholder="play.example.com" />
      <input class="port" bind:value={port} inputmode="numeric" placeholder="25565" />
    </div>
    <label class="item-row toggle">
      <div class="text"><span class="title">베드락 크로스플레이</span><span class="desc">Geyser로 베드락에서도 들어와요</span></div>
      <input type="checkbox" class="switch" bind:checked={crossplay} />
    </label>
    {#if crossplay}
      <div class="item-row">
        <div class="text"><span class="title">베드락 주소</span></div>
        <input bind:value={bedrockHost} placeholder={host || '같은 주소'} />
        <input
          class="port"
          bind:value={bedrockPort}
          inputmode="numeric"
          placeholder={autoBedrockPort}
          title="도트 서버 엔진의 네트워크는 프록시 포트 다음 번호예요."
        />
      </div>
    {/if}
  </div>
  {@render hostNote()}

  <div class="section-title">
    <span class="grow">구성</span>
    <div class="seg">
      <button class:on={layout === 'network'} onclick={() => (layout = 'network')}>네트워크</button>
      <button class:on={layout === 'single'} onclick={() => (layout = 'single')}>서버 하나</button>
    </div>
  </div>
  <div class="group">
    {#if layout === 'single'}
      <div class="item-row">
        <div class="text"><span class="title">서버 프로그램</span></div>
        <select class="narrow" value={singleSoftware} onchange={(e) => pickSoftware(e.currentTarget.value as SoftwareName)}>
          {#each softwareChoices as c}<option value={c.value}>{c.label}</option>{/each}
        </select>
        {#if serverLoader}
          <span class="muted small">판은 위의 모드 로더 판을 따라요</span>
        {:else}
          <input class="narrow" bind:value={singleVersion} placeholder={minecraft} />
        {/if}
      </div>
      {#if loaderMismatch && serverLoader}
        <div class="item-row">
          <span class="note warn">
            서버({SOFTWARE_LABEL[singleSoftware]})와 플레이어({loader === 'quilt' || loader === 'none' ? 'Quilt' : SOFTWARE_LABEL[loader]})의 모드 로더가 달라요. 서버와 플레이어가 같은 모드를 써야 하면 같은 로더로 맞추세요.
          </span>
        </div>
      {/if}
    {:else}
      <div class="item-row">
        <div class="text"><span class="title">Velocity 프록시</span></div>
        <input class="narrow" bind:value={proxyVersion} />
      </div>
      {#each backends as b, i}
        <div class="item-row">
          <div class="text"><span class="title">Paper 서버 {i + 1}</span></div>
          <input class="narrow" bind:value={b.name} placeholder="이름" />
          <input class="narrow mono" bind:value={b.id} placeholder="식별자" />
          <button class="icon-btn danger" title="빼기" onclick={() => backends.splice(i, 1)} disabled={backends.length <= 1}>
            <svg viewBox="0 0 12 12" width="11" height="11"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7" stroke="currentColor" stroke-width="1.4" /></svg>
          </button>
        </div>
      {/each}
      <div class="item-row">
        <button class="ghost" onclick={() => backends.push({ id: `server${backends.length + 1}`, name: `서버 ${backends.length + 1}` })}>+ 서버 더하기</button>
      </div>
    {/if}
  </div>

  <div class="row actions">
    <button onclick={() => (app.creating = false)}>취소</button>
    <button class="primary big" onclick={create} disabled={app.busy || !name.trim() || !id || !host.trim() || (loader !== 'none' && !loaderVersion.trim())}>만들기</button>
  </div>
{/if}
</div>

<style>
  .wrap {
    max-width: 760px;
  }
  h1 {
    margin: 4px 0 4px;
  }
  .lead {
    margin: 0 0 22px;
    font-size: 13.5px;
  }
  .item-row input.narrow,
  .item-row select.narrow {
    width: 150px;
  }
  .item-row input.port {
    width: 90px;
  }
  .pack {
    width: 100%;
    text-align: left;
    font: inherit;
    color: inherit;
  }
  .toggle {
    cursor: pointer;
  }
  .gap {
    margin-top: 8px;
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
    padding: 4px 12px;
    font-size: 13px;
    color: var(--muted);
  }
  .seg button.on {
    background: var(--glass-strong);
    color: var(--text);
    font-weight: 600;
  }
  .actions {
    justify-content: flex-end;
    margin-top: 22px;
  }
  .big {
    padding: 10px 28px;
  }
</style>
