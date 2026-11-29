// GitHub 저장소 목록·만들기 (계정 화면과 프로젝트 설정이 함께 쓴다)
import { call } from './api';

export interface RepoSummary {
  owner: string;
  name: string;
  fullName: string;
  description: string;
  private: boolean;
  canPush: boolean;
  defaultBranch: string;
  hasPages: boolean;
  /** 도트 퍼블리셔가 만든 저장소 */
  dot: boolean;
}

export interface RemoteProject {
  id: string;
  name: string;
  servers: { id: string; name: string; minecraft: string }[];
  /** 이 PC에 이미 있음 */
  here: boolean;
}

class GitHubState {
  connected = $state(false);
  login = $state<string | null>(null);
  deviceFlow = $state(false);
  repos = $state<RepoSummary[] | null>(null);

  async status() {
    const s = await call<{ connected: boolean; login?: string; deviceFlow: boolean }>('github.status');
    this.connected = s.connected;
    this.login = s.login ?? null;
    this.deviceFlow = s.deviceFlow;
    if (!s.connected) this.repos = null;
  }

  async loadRepos() {
    this.repos = await call<RepoSummary[]>('github.repos');
  }

  /** 새 공개 저장소 (Pages까지 켬) */
  async create(name: string) {
    const r = await call<{ owner: string; name: string; pages?: string }>('github.createRepo', { name });
    await this.loadRepos();
    return r;
  }
}

export const github = new GitHubState();
