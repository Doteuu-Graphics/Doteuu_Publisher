// 내 필수 모드: 모든 서버에 넣는 모드 목록 (코어 essentials.rs)
export interface Essential {
  id: string;
  slug: string;
  title: string;
  why?: string;
  place?: 'both' | 'server';
}
/** here 직접 넣음 · pack 모드팩이 가져옴 · missing 없음 · without 이 서버에는 넣지 않기로 함 */
export type EssentialState = 'here' | 'pack' | 'missing' | 'without';
export interface MissingEssentials {
  server: string;
  serverName: string;
  missing: Essential[];
}
