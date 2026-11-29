<script lang="ts">
  // GitHub 계정: 배포 폴더를 GitHub 저장소(Pages)와 릴리스에 올릴 때 쓴다.
  // 토큰은 OS 보호 저장소에만 두고 화면으로 다시 보내지 않는다.
  import { onMount } from 'svelte';
  import { call } from '../lib/api';
  import { app } from '../lib/state.svelte';
  import { github } from '../lib/github.svelte';
  import RepoList from './RepoList.svelte';

  interface Status {
    connected: boolean;
    login?: string;
    deviceFlow: boolean;
  }
  let status = $state<Status | null>(null);
  let token = $state('');
  let device = $state<{ user_code: string; verification_uri: string; device_code: string; interval: number } | null>(null);
  let waiting = $state(false);

  async function load() {
    status = (await app.run(() => call<Status>('github.status'))) ?? null;
    await app.run(() => github.status());
  }
  onMount(load);

  async function saveToken() {
    const r = await app.run(() => call<{ login: string }>('github.setToken', { token }));
    token = '';
    if (r) await load();
  }

  async function disconnect() {
    await app.run(() => call('github.disconnect'));
    await load();
  }

  async function startDevice() {
    const d = await app.run(() =>
      call<{ user_code: string; verification_uri: string; device_code: string; interval: number }>('github.deviceStart'),
    );
    if (!d) return;
    device = d;
    waiting = true;
    let interval = Math.max(5, d.interval) * 1000;
    while (waiting && device) {
      await new Promise((r) => setTimeout(r, interval));
      if (!waiting) break;
      const r = await app.run(() => call<{ state: string; login?: string }>('github.devicePoll', { deviceCode: d.device_code }));
      if (!r) break;
      if (r.state === 'slowDown') interval += 5000;
      else if (r.state === 'done') {
        waiting = false;
        device = null;
        await load();
      } else if (r.state === 'denied' || r.state === 'expired') {
        app.error = r.state === 'denied' ? 'GitHub에서 연결을 거절했어요.' : '코드가 만료됐어요. 다시 시도하세요.';
        waiting = false;
        device = null;
      }
    }
  }

  const TOKEN_HELP =
    'GitHub → Settings → Developer settings → Fine-grained tokens에서 만들어요.\n' +
    '· 퍼블리셔가 저장소를 만들게: All repositories + Administration·Contents·Pages 읽기·쓰기\n' +
    '· 좁게: 직접 만든 공개 저장소 하나 + Contents·Pages 읽기·쓰기\n' +
    '토큰은 이 PC의 Windows 자격 증명 관리자에만 저장돼요.';
</script>

<div class="wrap">
  <h1>계정</h1>

  <div class="group">
    <div class="item-row">
      <span class="avatar">
        <svg viewBox="0 0 24 24" width="20" height="20" fill="currentColor" aria-hidden="true"
          ><path
            d="M12 .5a11.5 11.5 0 0 0-3.64 22.41c.58.1.79-.25.79-.56v-2c-3.2.7-3.88-1.37-3.88-1.37-.52-1.33-1.28-1.69-1.28-1.69-1.05-.72.08-.7.08-.7 1.16.08 1.77 1.19 1.77 1.19 1.03 1.77 2.7 1.26 3.36.96.1-.75.4-1.26.73-1.55-2.55-.29-5.24-1.28-5.24-5.69 0-1.26.45-2.29 1.19-3.1-.12-.29-.52-1.46.11-3.05 0 0 .97-.31 3.17 1.18a11 11 0 0 1 5.77 0c2.2-1.49 3.17-1.18 3.17-1.18.63 1.59.23 2.76.11 3.05.74.81 1.19 1.84 1.19 3.1 0 4.42-2.7 5.39-5.26 5.68.41.36.78 1.06.78 2.14v3.17c0 .31.21.67.8.56A11.5 11.5 0 0 0 12 .5z"
          /></svg
        >
      </span>
      <div class="text">
        <span class="title">GitHub</span>
        <span class="desc">{status?.connected ? (status.login ?? '연결됨') : '배포 파일을 올릴 곳이에요'}</span>
      </div>
      {#if status?.connected}
        <button class="ghost danger" onclick={disconnect}>연결 끊기</button>
      {:else if status?.deviceFlow && !device}
        <button class="primary" onclick={startDevice}>GitHub로 연결</button>
      {/if}
    </div>

    {#if device}
      <div class="item-row device">
        <div class="text">
          <span class="title">아래 코드를 GitHub에 넣고 승인하세요</span>
          <span class="desc mono">{device.verification_uri}</span>
        </div>
        <code class="code">{device.user_code}</code>
        <button class="ghost" onclick={() => ((waiting = false), (device = null))}>취소</button>
      </div>
    {/if}

    {#if status && !status.connected}
      <div class="item-row">
        <div class="text">
          <span class="title">토큰으로 연결</span>
          <span class="desc help" title={TOKEN_HELP}>세분화된 개인 액세스 토큰 · 권한 안내</span>
        </div>
        <input type="password" autocomplete="off" bind:value={token} placeholder="github_pat_…" />
        <button onclick={saveToken} disabled={app.busy || !token.trim()}>연결</button>
      </div>
    {/if}
  </div>

  {#if status?.connected}<RepoList />{/if}
</div>

<style>
  .wrap {
    max-width: 760px;
  }
  h1 {
    margin: 4px 0 20px;
  }
  .avatar {
    width: 36px;
    height: 36px;
    border-radius: 18px;
    background: var(--glass);
    display: grid;
    place-items: center;
    flex: none;
  }
  .help {
    cursor: help;
    text-decoration: underline dotted;
    text-underline-offset: 3px;
  }
  .item-row input {
    width: 240px;
  }
  .device {
    background: var(--accent-soft) !important;
  }
  .code {
    font-family: var(--mono);
    font-size: 20px;
    letter-spacing: 0.12em;
    font-weight: 700;
  }
</style>
