// 테마: 시스템 / 어둡게 / 밝게. 이 PC에서만 기억한다 (실패해도 시스템 테마로 동작).
export type Theme = 'system' | 'dark' | 'light';
const KEY = 'dp.theme';

export function loadTheme(): Theme {
  try {
    const v = localStorage.getItem(KEY);
    if (v === 'dark' || v === 'light') return v;
  } catch {
    /* 저장소를 못 쓰면 시스템 */
  }
  return 'system';
}

export function applyTheme(t: Theme) {
  if (t === 'system') document.documentElement.removeAttribute('data-theme');
  else document.documentElement.setAttribute('data-theme', t);
  try {
    localStorage.setItem(KEY, t);
  } catch {
    /* 무시 */
  }
}
