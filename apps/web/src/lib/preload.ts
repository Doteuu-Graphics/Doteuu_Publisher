// 프리로드 탭이 함께 쓰는 형식 (dp-core preload.rs와 같게)
export interface JarRow {
  id: string;
  name: string;
  targets: string[];
  item: string | null;
  texts: number;
  missing: number;
  keys: number;
  commands: string[][];
  configs: { entry: string; path: string; size: number }[];
  messages: string[];
}
export interface Alias {
  alias: string;
  command: string;
}
export interface Scan {
  jars: JarRow[];
  waiting: number;
  /** 모드팩이 서버로 가져오는 설정 파일 */
  packConfigs: { entry: string; path: string; size: number }[];
  packTargets: string[];
  aliases: Alias[];
  aliasesWithoutMod: string[];
  failed: { name: string; reason: string }[];
}
