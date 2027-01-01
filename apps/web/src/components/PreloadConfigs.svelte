<script lang="ts">
  // jar 안에 든 기본 설정 파일을 서버가 켜지기 전에 고쳐 둔다 (저장은 "서버 설정" 탭과 같은 길)
  import { call, formatSize, targetName, type Project } from '../lib/api';
  import type { JarRow, Scan } from '../lib/preload';
  import { app } from '../lib/state.svelte';

  let { scan }: { scan: Scan } = $props();

  const p = $derived(app.current!);
  const hasWork = $derived(!!app.dist?.work);
  const servers = (j: JarRow) => j.targets.filter((t) => p.targets.some((x) => x.id === t));
  interface Row {
    jar: string;
    from: string;
    target: string;
    entry: string;
    path: string;
    size: number;
  }
  let find = $state('');
  const rows = $derived.by<Row[]>(() => [
    ...mods.flatMap((j) => servers(j).flatMap((t) => j.configs.map((c) => ({ jar: j.id, from: j.name, target: t, ...c })))),
    ...scan.packTargets.flatMap((t) => scan.packConfigs.map((c) => ({ jar: '', from: '모드팩', target: t, ...c }))),
  ]);
  const shown = $derived(rows.filter((r) => `${r.path} ${r.from}`.toLowerCase().includes(find.trim().toLowerCase())).slice(0, 150));
  const mods = $derived(scan.jars.filter((j) => j.configs.length && servers(j).length));
  const modServer = $derived(p.targets.some((t) => ['fabric', 'neoforge', 'forge'].includes(t.software.name)));
  const own = $derived(new Set(p.items.flatMap((i) => i.placements.map((x) => `${x.target}/${x.path}`))));

  let open = $state<{ target: string; path: string } | null>(null);
  let text = $state('');
  let first = $state('');
  let problem = $state<{ line: number; message: string } | null>(null);
  let note = $state('');

  async function edit({ jar, entry, path, target }: Row) {
    const r = await app.run(() => call<{ text: string }>('preload.config', { projectId: p.id, jar, entry }));
    if (!r) return;
    open = { target, path };
    text = first = r.text.replaceAll('\r\n', '\n');
    problem = null;
    note = '';
  }

  async function save(force = false) {
    if (!open) return;
    const r = await app.run(() =>
      call<{ project?: Project; problem?: NonNullable<typeof problem> }>('configs.save', { projectId: p.id, target: open!.target, path: open!.path, text, crlf: false, force }),
    );
    if (!r) return;
    problem = r.problem ?? null;
    if (!r.project) return;
    app.replace(r.project);
    note = `${open.path}을(를) 저장했어요. 다음 게시에 담겨요. 이어서 고치는 일은 "서버 설정" 탭에서 해요.`;
    open = null;
  }
</script>

{#if modServer}
  <p class="note">모드의 설정은 거의 다 처음 켤 때 만들어져서 jar 안에는 없어요. 여기에는 모드팩이 함께 가져오는 설정이 나와요. 나머지는 서버를 한 번 켠 뒤 서버 엔진에서 "설정 보내기"를 하면 <button class="link" onclick={() => (app.tab = 'configs')}>서버 설정</button> 탭에서 모두 고칠 수 있어요.</p>
{/if}
{#if rows.length && !hasWork}<p class="note warn">설정에는 비밀값이 들어가기 쉬워 비공개 작업 저장소에 둬요. 프로젝트 설정에서 작업 저장소를 먼저 정하세요.</p>{/if}
{#if note}<p class="note ok">{note}</p>{/if}

{#if rows.length > 10}<input class="find" placeholder="파일·모드 이름으로 찾기" bind:value={find} />{/if}
<div class="group">
  {#each shown as r (`${r.jar}/${r.target}/${r.entry}`)}
        <div class="item-row slim">
          <div class="text"><span class="title mono">{r.path}</span><span class="desc">{r.from} · {targetName(p, r.target)} · {formatSize(r.size)}</span></div>
          {#if own.has(`${r.target}/${r.path}`)}<span class="chip accent">이미 고침</span><button onclick={() => (app.tab = 'configs')}>서버 설정에서</button>
          {:else}<button onclick={() => edit(r)} disabled={app.busy || !hasWork}>미리 고치기</button>{/if}
        </div>
        {#if open?.target === r.target && open.path === r.path}
          <div class="editor">
            <textarea class="mono" rows="18" spellcheck="false" bind:value={text}></textarea>
            {#if problem}<p class="note warn">{problem.line}번째 줄: {problem.message} <button class="link" onclick={() => save(true)}>그래도 저장</button></p>{/if}
            <div class="row">
              <span class="grow"></span>
              <button class="ghost" onclick={() => (open = null)}>닫기</button>
              <button class="primary" onclick={() => save()} disabled={text === first || app.busy}>저장</button>
            </div>
          </div>
        {/if}
  {:else}
    <div class="item-row slim"><span class="muted">파일 안에 든 설정이 없어요.</span></div>
  {/each}
</div>
{#if shown.length === 150}<p class="muted small">150개까지 보여요. 찾기로 좁혀 보세요.</p>{/if}

<style>
  .slim {
    min-height: 46px;
    padding-top: 7px;
    padding-bottom: 7px;
  }
  .find {
    width: 260px;
    margin: 8px 0;
  }
  .editor {
    padding: 10px 16px 14px;
    border-top: 1px solid var(--separator);
  }
  .editor textarea {
    width: 100%;
  }
  .link {
    background: transparent;
    padding: 0;
    color: var(--accent-ink);
    text-decoration: underline;
  }
</style>
