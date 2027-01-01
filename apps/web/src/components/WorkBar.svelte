<script lang="ts">
  // 작업 저장소 상태 한 줄: 저장됨 / 저장하지 않은 변경 / 다른 PC의 더 새 작업
  import { app } from '../lib/state.svelte';
  import { when, work } from '../lib/work.svelte';

  /** 서버 화면에서는 알릴 것이 있을 때만 */
  let { quiet = false }: { quiet?: boolean } = $props();

  const d = $derived(app.dist!);
  const s = $derived(work.id === d.id ? work.status : null);
  const repo = $derived(`${d.work?.owner}/${d.work?.repo}`);

  $effect(() => {
    void work.refresh(d.id);
  });

  const line = $derived.by(() => {
    if (work.running) return `${work.progress ?? '작업 저장소와 맞추는 중'}…`;
    if (!s) return work.error ? '' : '작업 저장소를 확인하는 중…';
    const at = s.savedAt ? when(s.savedAt) : '';
    return {
      unsaved: '아직 저장하지 않았어요',
      same: `저장됨 · ${at}`,
      ahead: `저장하지 않은 변경이 있어요 · 마지막 저장 ${at}`,
      behind: '',
      diverged: '',
    }[s.standing];
  });

  function take(force: boolean) {
    if (force && !confirm('이 PC에서 고친 내용 대신 작업 저장소의 내용을 쓸까요?\n이 PC에 있던 것은 데이터 폴더의 trash로 옮겨 둬요.')) return;
    void work.load(d.id, force);
  }
  function overwrite() {
    if (!confirm('작업 저장소의 내용을 이 PC의 내용으로 덮어쓸까요?\n다른 PC에서 저장한 것은 저장소의 커밋 기록에만 남아요.')) return;
    void work.save(d.id, true);
  }
</script>

{#if s?.standing === 'behind' && !work.running}
  <div class="note warn bar">
    <span class="grow">다른 PC에서 저장한 더 새 작업이 있어요 ({s.savedAt ? when(s.savedAt) : ''}). 받아서 이어서 하세요.</span>
    <button class="primary" onclick={() => take(false)} disabled={app.busy}>받기</button>
  </div>
{:else if s?.standing === 'diverged' && !work.running}
  <div class="note warn bar">
    <span class="grow">
      이 PC의 내용과 작업 저장소의 내용({s.savedAt ? when(s.savedAt) : ''} 저장)이 서로 달라요. 어느 쪽으로 이어서 할지 골라 주세요.
    </span>
    <button class="primary" onclick={() => take(true)} disabled={app.busy}>저장소 것 받기</button>
    <button onclick={overwrite} disabled={app.busy}>이 PC 것으로 저장</button>
  </div>
{:else if line && !quiet}
  <div class="bar quiet" title={repo}>
    <span>{line}</span>
    {#if !work.running && (s?.standing === 'ahead' || s?.standing === 'unsaved')}
      <button class="ghost" onclick={() => work.save(d.id)} disabled={app.busy}>지금 저장</button>
    {/if}
  </div>
{/if}
{#if work.error && !work.running}
  <div class="note danger bar">
    <span class="grow">{work.error}</span>
    <button onclick={() => work.refresh(d.id)}>다시 확인</button>
  </div>
{/if}

<style>
  .bar {
    display: flex;
    align-items: center;
    gap: 10px;
    margin: 0 0 14px;
  }
  .quiet {
    font-size: 12.5px;
    color: var(--muted);
    min-height: 28px;
  }
</style>
