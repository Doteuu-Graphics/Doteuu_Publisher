// 게임의 키 이름(key.keyboard.…) ↔ 화면 글자·브라우저 키 입력
const NAMED: Record<string, [string, string]> = {
  Space: ['space', '스페이스'],
  ShiftLeft: ['left.shift', '왼쪽 Shift'],
  ShiftRight: ['right.shift', '오른쪽 Shift'],
  ControlLeft: ['left.control', '왼쪽 Ctrl'],
  ControlRight: ['right.control', '오른쪽 Ctrl'],
  AltLeft: ['left.alt', '왼쪽 Alt'],
  AltRight: ['right.alt', '오른쪽 Alt'],
  Tab: ['tab', 'Tab'],
  Enter: ['enter', 'Enter'],
  Backspace: ['backspace', 'Backspace'],
  CapsLock: ['caps.lock', 'Caps Lock'],
  Insert: ['insert', 'Insert'],
  Delete: ['delete', 'Delete'],
  Home: ['home', 'Home'],
  End: ['end', 'End'],
  PageUp: ['page.up', 'Page Up'],
  PageDown: ['page.down', 'Page Down'],
  Pause: ['pause', 'Pause'],
  ArrowUp: ['up', '↑'],
  ArrowDown: ['down', '↓'],
  ArrowLeft: ['left', '←'],
  ArrowRight: ['right', '→'],
  Backquote: ['grave.accent', '`'],
  Minus: ['minus', '-'],
  Equal: ['equal', '='],
  BracketLeft: ['left.bracket', '['],
  BracketRight: ['right.bracket', ']'],
  Backslash: ['backslash', '\\'],
  Semicolon: ['semicolon', ';'],
  Quote: ['apostrophe', "'"],
  Comma: ['comma', ','],
  Period: ['period', '.'],
  Slash: ['slash', '/'],
  NumpadAdd: ['keypad.add', '숫자판 +'],
  NumpadSubtract: ['keypad.subtract', '숫자판 -'],
  NumpadMultiply: ['keypad.multiply', '숫자판 *'],
  NumpadDivide: ['keypad.divide', '숫자판 /'],
  NumpadDecimal: ['keypad.decimal', '숫자판 .'],
  NumpadEnter: ['keypad.enter', '숫자판 Enter'],
};
const LABEL = new Map(Object.values(NAMED));
const MOUSE: Record<string, string> = { left: '마우스 왼쪽', right: '마우스 오른쪽', middle: '마우스 휠' };

export const NO_KEY = 'key.keyboard.unknown';

/** `KeyboardEvent.code` → 게임 키. 게임이 모르는 키면 null */
export function keyOfCode(code: string): string | null {
  const simple = /^Key([A-Z])$/.exec(code)?.[1] ?? /^Digit(\d)$/.exec(code)?.[1] ?? /^(F(?:[1-9]|1\d|2[0-5]))$/.exec(code)?.[1];
  const pad = /^Numpad(\d)$/.exec(code)?.[1];
  const name = simple?.toLowerCase() ?? (pad ? `keypad.${pad}` : NAMED[code]?.[0]);
  return name ? `key.keyboard.${name}` : null;
}

/** `MouseEvent.button` → 게임 키 (0 왼쪽, 1 휠, 2 오른쪽, 3·4 옆 단추) */
export const keyOfButton = (button: number) => `key.mouse.${['left', 'middle', 'right'][button] ?? button + 1}`;

export function keyLabel(key: string | null | undefined): string {
  if (!key) return '모름';
  if (key === NO_KEY) return '없음';
  const mouse = /^key\.mouse\.(.+)$/.exec(key)?.[1];
  if (mouse) return MOUSE[mouse] ?? `마우스 ${mouse}번`;
  const name = key.replace(/^key\.keyboard\./, '');
  const pad = /^keypad\.(\d)$/.exec(name)?.[1];
  // 한국어 자판에는 없는 키
  if (name.startsWith('world.')) return `해외 자판 키 ${name.slice(6)}`;
  return LABEL.get(name) ?? (pad ? `숫자판 ${pad}` : name.toUpperCase());
}
