// 화면 전체가 함께 보는 상태.
// 프로젝트(Dist) = 런처 하나가 읽는 배포 하나 — 그 안에 서버(Project) 여러 개.
import { untrack } from 'svelte';
import { call, type Dist, type DistSummary, type Project } from './api';

/** 서버 화면의 탭 */
export type Tab = 'content' | 'preload' | 'l10n' | 'files' | 'configs' | 'notices' | 'servers' | 'settings';
export const TABS: { id: Tab; label: string }[] = [
  { id: 'content', label: '모드·플러그인' },
  { id: 'preload', label: '프리로드' },
  { id: 'l10n', label: '한글화' },
  { id: 'files', label: '파일' },
  { id: 'configs', label: '서버 설정' },
  { id: 'notices', label: '공지' },
  { id: 'servers', label: '구성' },
  { id: 'settings', label: '설정' },
];

/** 프로젝트 화면의 탭 */
export type ProjectTab = 'servers' | 'publish' | 'settings';
export const PROJECT_TABS: { id: ProjectTab; label: string }[] = [
  { id: 'servers', label: '서버' },
  { id: 'publish', label: '게시' },
  { id: 'settings', label: '설정' },
];

export type View = 'dashboard' | 'projects' | 'project' | 'server' | 'new-project' | 'new-server' | 'settings' | 'account';

class AppState {
  dists = $state<DistSummary[]>([]);
  /** 열린 프로젝트 */
  dist = $state<Dist | null>(null);
  /** 열린 서버 */
  current = $state<Project | null>(null);
  view = $state<View>('dashboard');
  tab = $state<Tab>('content');
  projectTab = $state<ProjectTab>('servers');
  /** 새 서버 화면을 닫으면 돌아갈 곳 */
  get creating() {
    return this.view === 'new-server';
  }
  set creating(v: boolean) {
    this.view = v ? 'new-server' : 'project';
  }
  error = $state('');
  dataDir = $state('');
  /** 도는 일의 수: 하나가 먼저 끝나도 나머지가 끝날 때까지 바쁘다 */
  private running = $state(0);
  get busy() {
    return this.running > 0;
  }

  async loadList() {
    this.dists = await call<DistSummary[]>('dists.list');
  }

  async openDist(id: string, tab: ProjectTab = 'servers') {
    this.error = '';
    this.dist = await call<Dist>('dists.get', { distId: id });
    this.current = null;
    this.projectTab = tab;
    this.view = 'project';
  }

  /** 서버 열기 (그 서버의 프로젝트도 함께) */
  async open(id: string) {
    this.error = '';
    const owner = this.dists.find((d) => d.servers.some((s) => s.id === id));
    if (owner && this.dist?.id !== owner.id) this.dist = await call<Dist>('dists.get', { distId: owner.id });
    this.current = await call<Project>('projects.get', { projectId: id });
    this.view = 'server';
  }

  /** 코어가 돌려준 새 서버로 바꾼다 (추가·삭제·버전 변경 결과) */
  replace(p: Project) {
    this.current = p;
    for (const d of this.dists) {
      const s = d.servers.find((x) => x.id === p.id);
      if (s) {
        s.name = p.name;
        s.items = p.items.length;
        s.servers = p.targets.length;
        s.minecraft = p.minecraft;
      }
    }
  }

  /** 저장은 한 번에 하나씩: 빨리 이어서 고쳐도 앞의 변경이 덮이지 않게 */
  private saving: Promise<void> = Promise.resolve();
  private saveSeq = 0;
  /** 화면에서 고친 횟수. 오래 걸리는 일의 결과가 그사이의 편집을 덮지 않는지 볼 때 쓴다 */
  get edits() {
    return this.saveSeq;
  }
  /** 저장 중인 편집이 끝날 때까지 */
  settled() {
    return this.saving;
  }

  /** 화면에서 고친 서버를 저장한다. 실패하면 저장된 상태로 되돌린다 */
  async save(p: Project) {
    this.error = '';
    const draft = $state.snapshot(p) as Project;
    // 다음 편집이 이 변경을 바탕으로 하도록 화면부터 바꾼다
    this.current = draft;
    const seq = ++this.saveSeq;
    const run = this.saving.then(async () => {
      try {
        const saved = await call<Project>('projects.save', { project: draft });
        // 그사이 더 새 편집이 있으면 화면은 그것을 남긴다
        if (seq === this.saveSeq) this.replace(saved);
      } catch (e) {
        this.error = (e as Error).message;
        await this.open(p.id);
      }
    });
    this.saving = run;
    await run;
  }

  /** 프로젝트 저장 (이름·서버 순서·올릴 곳) */
  async saveDist(d: Dist) {
    this.error = '';
    const draft = $state.snapshot(d) as Dist;
    this.dist = draft;
    try {
      this.dist = await call<Dist>('dists.save', { dist: draft });
      await this.loadList();
    } catch (e) {
      this.error = (e as Error).message;
      this.dist = await call<Dist>('dists.get', { distId: d.id });
    }
  }

  /** 오류를 화면 위에 보여 주는 실행 */
  async run<T>(f: () => Promise<T>): Promise<T | undefined> {
    this.error = '';
    // $effect 안에서 불러도 이 수를 읽은 것으로 치지 않는다: 치면 늘리고 줄일 때마다 그 $effect가 끝없이 다시 돈다
    untrack(() => this.running++);
    try {
      return await f();
    } catch (e) {
      this.error = (e as Error).message;
      return undefined;
    } finally {
      this.running--;
    }
  }
}

export const app = new AppState();

/** 이름에서 식별자 제안 (영문·숫자만 남김) */
export function suggestId(name: string): string {
  return name
    .toLowerCase()
    .replace(/[^a-z0-9._-]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 64);
}
