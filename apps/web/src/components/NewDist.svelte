<script lang="ts">
  import { call, type Dist } from '../lib/api';
  import { app, suggestId } from '../lib/state.svelte';

  let name = $state('');
  let id = $state('');
  let idTouched = $state(false);
  $effect(() => {
    if (!idTouched) id = suggestId(name);
  });

  async function create() {
    const d = await app.run(() => call<Dist>('dists.create', { id, name: name.trim() }));
    if (!d) return;
    await app.loadList();
    await app.openDist(d.id);
    // 빈 프로젝트는 바로 첫 서버 만들기로
    app.view = 'new-server';
  }
</script>

<div class="wrap">
  <h1>새 프로젝트</h1>
  <p class="lead muted">
    런처 하나에 보일 서버 목록이에요. 만든 뒤 서버를 넣고, 게시하면 주소 하나(distribution.json)로 런처에 나눠 줄 수 있어요.
  </p>

  <div class="group">
    <div class="item-row">
      <div class="text"><span class="title">이름</span></div>
      <input bind:value={name} placeholder="도트 서버" />
    </div>
    <div class="item-row">
      <div class="text"><span class="title">식별자</span><span class="desc">영문·숫자, 나중에 바꾸지 않아요</span></div>
      <input class="mono" bind:value={id} oninput={() => (idTouched = true)} placeholder="dot-servers" />
    </div>
  </div>

  <div class="row actions">
    <button onclick={() => (app.view = 'projects')}>취소</button>
    <button class="primary big" onclick={create} disabled={app.busy || !name.trim() || !id}>만들고 서버 추가</button>
  </div>
</div>

<style>
  .wrap {
    max-width: 720px;
  }
  h1 {
    margin: 4px 0 4px;
  }
  .lead {
    margin: 0 0 22px;
    font-size: 13.5px;
  }
  .actions {
    justify-content: flex-end;
    margin-top: 22px;
  }
  .big {
    padding: 10px 24px;
  }
</style>
