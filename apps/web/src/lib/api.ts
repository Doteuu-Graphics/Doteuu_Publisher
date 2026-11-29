// 코어 호출 하나: 데스크톱 앱에서는 Tauri IPC, 브라우저 개발에서는 dp-dev의 /rpc.
import { invoke } from '@tauri-apps/api/core';

export class ApiError extends Error {
  constructor(
    public kind: string,
    message: string,
  ) {
    super(message);
  }
}

const inTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

export async function call<T = unknown>(method: string, params: Record<string, unknown> = {}): Promise<T> {
  if (inTauri) {
    try {
      return await invoke<T>('rpc', { method, params });
    } catch (e) {
      const err = e as { kind?: string; message?: string };
      throw new ApiError(err?.kind ?? 'unknown', err?.message ?? String(e));
    }
  }
  const res = await fetch('/rpc', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-Dot-Dev': '1' },
    body: JSON.stringify({ method, params }),
  });
  if (!res.ok) throw new ApiError('http', `개발용 다리(dp-dev)가 응답하지 않아요 (${res.status}).`);
  const body = await res.json();
  if (!body.ok) throw new ApiError(body.error.kind, body.error.message);
  return body.result as T;
}

/** Modrinth 페이지를 시스템 브라우저로 연다 */
export async function openUrl(url: string) {
  if (inTauri) await invoke('open_url', { url });
  else window.open(url, '_blank', 'noopener');
}

// ---- 코어 형식 (dp-core project.rs와 같게) ----
export type SoftwareName = 'vanilla' | 'paper' | 'purpur' | 'velocity' | 'fabric';
export type Role = 'single' | 'proxy' | 'backend';
export type Sync = 'enforce' | 'initial';

export interface Address {
  host: string;
  port?: number;
}
export interface Software {
  name: SoftwareName;
  version: string;
  build?: string;
}
export interface Target {
  id: string;
  name: string;
  role: Role;
  software: Software;
  managed?: string[];
}
export interface Group {
  id: string;
  name: string;
  description?: string;
  default: boolean;
}
export interface RemoteFile {
  versionId: string;
  versionNumber: string;
  loaders: string[];
  url: string;
  filename: string;
  size: number;
  sha512: string;
  sha1?: string;
}
export interface Placement {
  target: string;
  path: string;
  sync?: Sync;
  group?: string;
  file?: RemoteFile;
}
export type ItemSource =
  | { provider: 'modrinth'; projectId: string; slug: string; projectType: string }
  | { provider: 'local'; path: string };
export interface Item {
  id: string;
  name: string;
  source: ItemSource;
  placements: Placement[];
  notes?: string[];
}
export interface Project {
  format: string;
  schemaVersion: number;
  id: string;
  name: string;
  description?: string;
  version: string;
  minecraft: string;
  loader?: { type: string; version: string };
  address: Address;
  bedrock?: Address;
  channel: { id: string; name: string };
  targets: Target[];
  groups: Group[];
  items: Item[];
  clientManaged: string[];
  publishDir: string;
  storage?: Storage;
}
export interface Storage {
  kind: 'github';
  owner: string;
  repo: string;
  branch: string;
  release: string;
}
export interface Uploaded {
  repository: string;
  commit: string;
  filesUploaded: number;
  filesKept: number;
  pages?: string;
  distributionUrls: string[];
}
export interface ProjectSummary {
  id: string;
  name: string;
  minecraft: string;
  servers: number;
  items: number;
}
export interface SearchHit {
  project_id: string;
  slug: string;
  title: string;
  description: string;
  project_type: string;
  categories: string[];
  icon_url?: string;
  downloads: number;
}
export interface VersionChoice {
  id: string;
  versionNumber: string;
  versionType: string;
  loaders: string[];
  environment?: string;
  datePublished: string;
  file: RemoteFile;
}
export interface Problem {
  item?: string;
  target: string;
  message: string;
}
export interface Published {
  dir: string;
  clientManifest: string;
  serverManifests: [string, string][];
  counts: [string, number][];
  objectsWritten: number;
  updatedAt: string;
}

export const CLIENT = 'client';

export function targetName(p: Project, id: string): string {
  if (id === CLIENT) return '클라이언트';
  return p.targets.find((t) => t.id === id)?.name ?? id;
}

export function formatSize(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}
