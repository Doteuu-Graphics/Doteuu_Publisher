// 화면 전체가 함께 보는 상태: 프로젝트 목록과 열린 프로젝트.
import { call, type Project, type ProjectSummary } from './api';

class AppState {
  projects = $state<ProjectSummary[]>([]);
  current = $state<Project | null>(null);
  creating = $state(false);
  error = $state('');
  busy = $state(false);

  async loadList() {
    this.projects = await call<ProjectSummary[]>('projects.list');
  }

  async open(id: string) {
    this.error = '';
    this.creating = false;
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
  async save(p: Project) {
    this.error = '';
    try {
      this.replace(await call<Project>('projects.save', { project: $state.snapshot(p) }));
    } catch (e) {
      this.error = (e as Error).message;
      await this.open(p.id);
    }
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
