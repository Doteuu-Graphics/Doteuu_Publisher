<script lang="ts">
  // 저장소 계정 연결은 P2(저장소 올리기)에서 붙인다
</script>

<div class="wrap">
  <h1>계정</h1>
  <section class="card">
    <div class="row">
      <span class="avatar">
        <svg viewBox="0 0 24 24" width="22" height="22" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="12" cy="8" r="4" /><path d="M4 21c1.5-4 4.5-6 8-6s6.5 2 8 6" /></svg>
      </span>
      <div class="grow">
        <strong>연결된 저장소가 없어요</strong>
        <p class="muted small">
          배포 폴더를 GitHub Releases·Cloudflare R2 같은 저장소에 올리는 기능(다음 단계)에서 여기서 계정을 연결해요. 지금은 배포 폴더를
          직접 올려 주세요.
        </p>
      </div>
      <button disabled>GitHub 연결 (준비 중)</button>
    </div>
  </section>
</div>

<style>
  .wrap {
    max-width: 720px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  p {
    margin: 2px 0 0;
  }
  .avatar {
    width: 44px;
    height: 44px;
    border-radius: 22px;
    background: var(--accent-soft);
    color: var(--accent-ink);
    display: grid;
    place-items: center;
    flex: none;
  }
</style>
