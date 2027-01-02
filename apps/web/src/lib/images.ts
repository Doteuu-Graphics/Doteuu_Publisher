// 서버의 files/ 폴더에 있는 이미지를 넣고 화면에 보여 주기.
import { call } from './api';

const shown = new Map<string, Promise<string>>();

/** files/ 이미지의 data: 주소. 한 번 읽은 것은 다시 읽지 않는다 */
export function fileImage(projectId: string, path: string): Promise<string> {
  const key = `${projectId}/${path}`;
  let url = shown.get(key);
  if (!url) {
    url = call<string>('files.image', { projectId, path });
    url.catch(() => shown.delete(key));
    shown.set(key, url);
  }
  return url;
}

/**
 * 화면에서 고른 파일을 files/launcher/ 폴더에 넣고 그 경로를 돌려준다.
 * keepBoth: 이름이 같은 다른 파일이 있으면 덮지 않고 새 이름(-2, -3…)으로 넣는다
 */
export async function putFile(projectId: string, file: File, keepBoth = false): Promise<string> {
  const buf = new Uint8Array(await file.arrayBuffer());
  let bin = '';
  for (let i = 0; i < buf.length; i += 0x8000) bin += String.fromCharCode(...buf.subarray(i, i + 0x8000));
  const name = `launcher/${file.name.replace(/[^\p{L}\p{N}._-]+/gu, '_')}`;
  const { path } = await call<{ path: string }>('files.put', { projectId, path: name, base64: btoa(bin), keepBoth });
  shown.delete(`${projectId}/${path}`);
  return path;
}
