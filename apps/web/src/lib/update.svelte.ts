// 퍼블리셔 자체 업데이트: 위쪽 막대의 판 표시와 업데이트 창이 함께 쓰는 상태.
// 켜진 뒤 30초에 한 번, 그 뒤 12시간마다 확인한다(설정에서 끌 수 있음).
import { invoke } from '@tauri-apps/api/core';
import { call } from './api';
import { inTauri } from './window';

export interface ReleaseAsset {
  id: number;
  name: string;
  size: number;
}

export interface AppRelease {
  tag: string;
  version: string;
  name: string;
  notes: string;
  publishedAt: string;
  prerelease: boolean;
  pageUrl: string;
  assets: ReleaseAsset[];
}

export interface AppUpdate {
  current: string;
  repo: string | null;
  pageUrl: string | null;
  package: 'installer' | 'portable' | 'manual';
  canInstall: boolean;
  autoCheck: boolean;
  prerelease: boolean;
  tokenSet: boolean;
  buildToken: boolean;
  checkedAt: string | null;
  latest: AppRelease | null;
  error: string | null;
  progress: { step: 'download' | 'verify' | 'install'; done: number; total: number } | null;
}

const FIRST_CHECK_MS = 30_000;
const CHECK_EVERY_MS = 12 * 60 * 60_000;

class UpdateStore {
  info = $state<AppUpdate | null>(null);
  open = $state(false);
  #timer: ReturnType<typeof setTimeout> | null = null;

  async load() {
    try {
      this.info = await call<AppUpdate>('update.status');
    } catch {
      /* 판 표시만 빠진다 */
    }
  }

  async check() {
    this.info = await call<AppUpdate>('update.check');
    return this.info;
  }

  /** 앱이 켜질 때 한 번 부른다 */
  start() {
    this.load();
    const tick = async () => {
      if (this.info?.autoCheck && this.info.repo) {
        try {
          await this.check();
        } catch {
          /* 다음 확인 때 */
        }
      }
      this.#timer = setTimeout(tick, CHECK_EVERY_MS);
    };
    if (!this.#timer) this.#timer = setTimeout(tick, FIRST_CHECK_MS);
  }

  /** 받고 확인한 뒤 앱을 끝낸다 (도우미가 설치하고 다시 띄운다) */
  async install() {
    const poll = setInterval(() => this.load(), 400);
    try {
      await call('update.install');
    } finally {
      clearInterval(poll);
      await this.load();
    }
    if (inTauri) await invoke('quit_for_update');
  }
}

export const updates = new UpdateStore();
