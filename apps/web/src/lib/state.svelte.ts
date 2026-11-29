// 화면 전체가 함께 보는 상태: 프로젝트 목록과 열린 프로젝트.
import { call, type Project, type ProjectSummary } from './api';

export type Tab = 'content' | 'l10n' | 'files' | 'servers' | 'publish' | 'settings';
export const TABS: { id: Tab; label: string }[] = [
  { id: 'content', label: '모드·플러그인' },
  { id: 'l10n', label: '한글화' },
  { id: 'files', label: '파일' },
  { id: 'servers', label: '서버' },
  { id: 'publish', label: '게시' },
  { id: 'settings', label: '설정' },
];

class AppState {
  projects = $state<ProjectSummary[]>([]);
  current = $state<Project | null>(null);
  /** 오른쪽 큰 영역에 보일 것 */
  view = $state<'project' | 'new' | 'settings' | 'account'>('project');
  /** 프로젝트 화면의 탭 (위쪽 막대에 있음) */
  tab = $state<Tab>('content');
  get creating() {
    return this.view === 'new';
  }
  set creating(v: boolean) {
    this.view = v ? 'new' : 'project';
  }
  error = $state('');
  dataDir = $state('');
  busy = $state(false);

  async loadList() {
    this.projects = await call<ProjectSummary[]>('projects.list');
  }

  async open(id: string) {
    this.error = '';
    this.view = 'project';
    this.current = await call<Project>('projects.get', { projectId: id });
  }

  /** 코어가 돌려준 새 프로젝트로 바꾼다 (추가·삭제·버전 변경 결과) */
  replace(p: Project) {
    this.current = p;
    const s = this.projects.find((x) => x.id === p.id);
    if (s) {
      s.name = p.name;
      s.items = p.items.length;
      s.servers = p.targets.length;
    }
  }

  /** 화면에서 고친 프로젝트를 저장한다. 실패하면 저장된 상태로 되돌린다 */
  /** 저장은 한 번에 하나씩: 빨리 이어서 고쳐도 앞의 변경이 덮이지 않게 */
  private saving: Promise<void> = Promise.resolve();
  private saveSeq = 0;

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

  /** 오류를 화면 위에 보여 주는 실행 */
  async run<T>(f: () => Promise<T>): Promise<T | undefined> {
    this.error = '';
    this.busy = true;
    try {
      return await f();
    } catch (e) {
      this.error = (e as Error).message;
      return undefined;
    } finally {
      this.busy = false;
    }
  }
}

export const app = new AppState();
