// 테두리 없는 창의 버튼 (도트 런처와 같은 위치: 오른쪽 위). 브라우저 개발 모드에서는 숨긴다.
import { getCurrentWindow } from '@tauri-apps/api/window';

export const inTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

export const win = {
  minimize: () => getCurrentWindow().minimize(),
  toggleMaximize: () => getCurrentWindow().toggleMaximize(),
  close: () => getCurrentWindow().close(),
  isMaximized: () => getCurrentWindow().isMaximized(),
  onResized: (f: () => void) => getCurrentWindow().onResized(f),
};
