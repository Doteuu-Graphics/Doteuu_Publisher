// 작업 저장소(비공개): 프로젝트 전체를 두고 다른 PC에서 이어서 한다.
// 이 PC에서 바뀐 것은 2분마다 확인해 저장하고, 다른 PC의 더 새 작업은 프로젝트를 열 때와 저장할 때 알아챈다.
import { call } from './api';
import { app } from './state.svelte';

export type Standing = 'unsaved' | 'same' | 'ahead' | 'behind' | 'diverged';
export interface WorkStatus {
  standing: Standing;
  savedAt: string | null;
  asked: boolean;
}
export interface WorkProject {
  id: string;
  name: string;
  servers: string[];
  savedAt: string;
  /** 이 PC에 같은 식별자의 프로젝트가 있음 */
  here: boolean;
}

const EVERY = 120_000;

class WorkState {
  /** 상태가 어느 프로젝트의 것인지 */
  id = $state<string | null>(null);
  status = $state<WorkStatus | null>(null);
  /** 저장하거나 받는 중 */
  running = $state(false);
  error = $state('');
  progress = $state<string | null>(null);
  /** 받을 때마다 늘어난다: 화면이 새 내용으로 다시 열리게 */
  taken = $state(0);

  constructor() {
    setInterval(() => void this.auto(), EVERY);
  }

  private async track<T>(f: () => Promise<T>): Promise<T | undefined> {
    if (this.running) return undefined;
    this.running = true;
    this.error = '';
    const timer = setInterval(async () => {
      try {
        this.progress = (await call<{ text: string | null }>('publish.progress', {})).text;
      } catch {
        /* 진행 상황은 보조 정보 */
      }
    }, 700);
    try {
      return await f();
    } catch (e) {
      this.error = (e as Error).message;
      return undefined;
    } finally {
      clearInterval(timer);
      this.progress = null;
      this.running = false;
    }
  }

  private set(id: string, s: WorkStatus | null) {
    if (app.dist?.id !== id) return;
    this.id = id;
    this.status = s;
  }

  /** GitHub에 물어보고 상태를 새로 읽는다 */
  async refresh(id: string) {
    if (this.id !== id) {
      this.id = id;
      this.status = null;
    }
    this.error = '';
    try {
      this.set(id, await call<WorkStatus | null>('work.status', { distId: id, ask: true }));
    } catch (e) {
      if (app.dist?.id === id) this.error = (e as Error).message;
    }
  }

  async save(id: string, force = false) {
    const s = await this.track(() => call<WorkStatus>('work.save', { distId: id, force }));
    if (s) this.set(id, s);
    return s;
  }

  /** 저장소의 작업으로 바꾼다 (이 PC에 있던 것은 휴지통으로) */
  async load(id: string, force = false) {
    const ok = await this.track(async () => {
      await call('work.load', { distId: id, force });
      await app.loadList();
      await app.openDist(id, app.projectTab);
      return true;
    });
    if (ok) this.taken++;
  }

  /** 이 PC에서 바뀐 것이 있으면 저장한다. 다른 PC의 작업과 겹치면 저장하지 않고 알린다 */
  private async auto() {
    const d = app.dist;
    if (!d?.work || this.running || app.busy) return;
    try {
      const s = await call<WorkStatus | null>('work.status', { distId: d.id });
      if (s?.standing !== 'ahead' || this.status?.standing === 'behind' || this.status?.standing === 'diverged') return;
    } catch {
      return;
    }
    if (!(await this.save(d.id))) {
      const message = this.error;
      await this.refresh(d.id);
      const now = this.status as WorkStatus | null;
      if (now?.standing !== 'behind' && now?.standing !== 'diverged') this.error ||= message;
    }
  }
}

export const work = new WorkState();

export const when = (at: string) =>
  new Date(at).toLocaleString('ko-KR', { month: 'long', day: 'numeric', hour: '2-digit', minute: '2-digit' });
