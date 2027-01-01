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

/**
 * 글자 파일 저장: 데스크톱 앱은 "다른 이름으로 저장" 창, 브라우저 개발 모드는 내려받기.
 * 저장한 경로(브라우저는 파일 이름)를, 취소하면 null을 돌려준다.
 */
export async function saveText(name: string, text: string): Promise<string | null> {
  if (inTauri) return invoke<string | null>('save_text', { name, text });
  return download(name, new Blob([text], { type: 'text/plain;charset=utf-8' }));
}

/** 그림 파일 저장 (saveText와 같게) */
export async function saveImage(name: string, image: Blob): Promise<string | null> {
  if (!inTauri) return download(name, image);
  const url = await new Promise<string>((done, fail) => {
    const r = new FileReader();
    r.onload = () => done(r.result as string);
    r.onerror = () => fail(r.error);
    r.readAsDataURL(image);
  });
  return invoke<string | null>('save_image', { name, data: url.slice(url.indexOf(',') + 1) });
}

function download(name: string, blob: Blob) {
  const a = document.createElement('a');
  a.href = URL.createObjectURL(blob);
  a.download = name;
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(a.href), 10_000);
  return name;
}

/** Modrinth 페이지를 시스템 브라우저로 연다 */
export async function openUrl(url: string) {
  if (inTauri) await invoke('open_url', { url });
  else window.open(url, '_blank', 'noopener');
}

// ---- 코어 형식 (dp-core project.rs와 같게) ----
export type SoftwareName = 'vanilla' | 'paper' | 'purpur' | 'velocity' | 'fabric' | 'neoforge' | 'forge';
/** 모드 서버의 로더 (아니면 null) */
export const modLoaderOf = (s: SoftwareName): 'fabric' | 'neoforge' | 'forge' | null =>
  s === 'fabric' || s === 'neoforge' || s === 'forge' ? s : null;
export const SOFTWARE_LABEL: Record<SoftwareName, string> = {
  vanilla: '바닐라',
  paper: 'Paper',
  purpur: 'Purpur',
  velocity: 'Velocity',
  fabric: 'Fabric',
  neoforge: 'NeoForge',
  forge: 'Forge',
};
export type Role = 'single' | 'proxy' | 'backend';
export type Sync = 'enforce' | 'initial' | 'update';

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
  | { provider: 'local'; path: string; version?: string; modId?: string }
  | { provider: 'dot'; modId: string; license?: string };
export interface Item {
  id: string;
  name: string;
  source: ItemSource;
  placements: Placement[];
  notes?: string[];
  /** 공개 저장소에 올리지 않음: 작업 저장소에만 두고 서버 엔진이 토큰으로 받는다 */
  private?: boolean;
  /** 서버 설정: 고치기 시작한 서버 쪽 내용의 해시 */
  basedOn?: string;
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
  /** Modrinth 모드팩 (dp-core modpack.rs) */
  modpack?: Modpack;
  clientManaged: string[];
  publishDir: string;
  storage?: Storage;
  allowIpAddress?: boolean;
  /** 플레이어의 멀티플레이 목록에 넣지 않음 (Core C-4) */
  noServerList?: boolean;
  /** 플레이어 options.txt에 합칠 키 (Core C-5) */
  commandAliases?: { alias: string; command: string }[];
  gameOptions?: { key: string; value: string; enforce: boolean }[];
  /** 게임에 줄 메모리, MiB (Core C-10) */
  memory?: { minimumMb?: number; recommendedMb?: number };
  icon?: ImageSource;
  banners?: ImageSource[];
  slideSeconds?: number;
}
export type PackSideName = 'both' | 'client' | 'server' | 'none';
export interface Modpack {
  projectId: string;
  slug: string;
  name: string;
  versionId: string;
  versionNumber: string;
  license?: string;
  url: string;
  size: number;
  sha512: string;
  choices?: Record<string, PackSideName>;
  /** 모드팩이 가져오는 Modrinth 프로젝트 */
  provides?: { projectId: string; name: string; side: PackSideName }[];
}
export interface PackSide {
  size: number;
  files: number;
  kinds: { kind: string; files: number; size: number }[];
}
export interface ModpackSummary {
  name: string;
  versionNumber: string;
  versionId: string;
  projectId: string;
  slug: string;
  minecraft: string;
  loader: { type: string; version: string };
  size: number;
  client: PackSide;
  server: PackSide;
  notes: string[];
}
/** 모드팩 파일의 종류 (맨 위 폴더) */
export const PACK_KINDS: Record<string, string> = {
  mods: '모드',
  datapacks: '데이터팩',
  resourcepacks: '리소스팩',
  shaderpacks: '쉐이더',
  config: '설정',
  other: '그 밖',
};
export type ImageSource = { kind: 'file'; path: string } | { kind: 'link'; url: string };

/** 공개 파일에 올라갈 주소의 종류 (dp-core check::host_kind와 같은 규칙) */
export function hostKind(host: string): 'name' | 'publicIp' | 'unreachable' {
  const h = host.trim().replace(/^\[|\]$/g, '').replace(/\.$/, '').toLowerCase();
  if (h === 'localhost' || h.endsWith('.localhost')) return 'unreachable';
  const v4 = h.match(/^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/);
  if (v4) {
    const [a, b, c] = v4.slice(1).map(Number);
    const local =
      a === 10 || a === 127 || a === 0 || (a === 172 && b >= 16 && b < 32) || (a === 192 && b === 168) || (a === 169 && b === 254) ||
      (a === 100 && b >= 64 && b < 128) || (a === 192 && b === 0 && c === 2) || (a === 198 && b === 51 && c === 100) ||
      (a === 203 && b === 0 && c === 113) || a >= 224;
    return local ? 'unreachable' : 'publicIp';
  }
  if (h.includes(':') && /^[0-9a-f:.]+$/.test(h)) {
    const local = h === '::1' || h === '::' || /^f[cd]/.test(h) || /^fe[89ab]/.test(h) || h.startsWith('2001:db8');
    return local ? 'unreachable' : 'publicIp';
  }
  return 'name';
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

/** 프로젝트 = 런처 하나가 읽는 distribution.json 하나 (서버 여러 개, 저장소 하나) */
export interface Dist {
  format: string;
  schemaVersion: number;
  id: string;
  name: string;
  description?: string;
  servers: string[];
  storage?: Storage;
  /** 비공개 작업 저장소 */
  work?: { owner: string; repo: string; branch: string };
  publishDir: string;
}
export interface DistSummary {
  id: string;
  name: string;
  repository?: string;
  servers: ProjectSummary[];
}
export interface DistProblem extends Problem {
  server: string;
  serverName: string;
}
export interface ServerPublished extends Published {
  id: string;
  name: string;
}
export interface DistPublished {
  dir: string;
  servers: ServerPublished[];
  notices: string[];
  updatedAt: string;
}
export interface Notice {
  id: string;
  title: string;
  publishedAt: string;
  summary?: string;
  image?: ImageSource;
  pinned: boolean;
  body: string;
}
/** 공지를 저장한 뒤 저장소에 올린 결과 */
export interface NoticeSync {
  published: 'github' | 'local' | 'failed' | 'none';
  commit?: string;
  error?: string;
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
