// 플레이어에게 나눠 줄 안내: 모드별 한글 명령어와 조작키를 모으고, 글과 그림으로 만든다
import { keyLabel, NO_KEY } from './keys';
import type { Scan } from './preload';

export interface GuideRow {
  id: string;
  kind: 'command' | 'key';
  /** 명령어는 `/도감`, 조작키는 하는 일 */
  text: string;
  /** 명령어는 원래 명령어(없으면 빈 글), 조작키는 키 이름 */
  aside: string;
}
export interface GuideGroup {
  name: string;
  rows: GuideRow[];
}
/** 모드 파일에서 읽히지 않아 직접 적은 줄 */
export interface OwnRow {
  text: string;
  aside: string;
}
export interface KeyRow {
  name: string;
  label: string;
  owner: string;
  game: boolean;
  default: string | null;
  value: string | null;
}

export const GAME = '마인크래프트 기본';
export const SERVER = '우리 서버';

/** 모드 이름에서 그림 글자와 괄호 설명을 뺀다: `Zoomify (Zoom)` → `Zoomify` */
const short = (name: string) =>
  name
    .replace(/\s*[[(][^\])]*[\])]/g, '')
    .replace(/[\p{Extended_Pictographic}\uFE0F]/gu, '')
    .trim() || name;

/** 글 앞에 붙은 모드 이름을 뺀다: `[Interactic] Pick up Item` → `Pick up Item` */
const plain = (label: string) => label.replace(/^\[[^\]]+\]\s*/, '') || label;

export function gather(scan: Scan, keys: KeyRow[], own: OwnRow[] = []): { groups: GuideGroup[]; noKey: number } {
  const groups = new Map<string, GuideRow[]>();
  const put = (name: string, row: GuideRow) => {
    const list = groups.get(name) ?? [];
    if (!list.some((r) => r.id === row.id)) list.push(row);
    groups.set(name, list);
  };
  for (const o of own) put(SERVER, { id: `o:${o.text}`, kind: o.text.startsWith('/') ? 'command' : 'key', text: o.text, aside: o.aside });
  for (const a of scan.aliases) {
    const words = a.command.split(' ');
    const has = (n: number) => scan.jars.find((j) => j.commands.some((c) => c.slice(0, n).join(' ') === words.slice(0, n).join(' ')));
    const jar = has(words.length) ?? has(1);
    put(jar ? short(jar.name) : SERVER, { id: `c:${a.alias}`, kind: 'command', text: `/${a.alias}`, aside: `/${a.command}` });
  }
  // 모드가 처음부터 한글로 만든 명령어
  for (const j of scan.jars) for (const c of j.commands) if (/[가-힣]/.test(c[0])) put(short(j.name), { id: `c:${c[0]}`, kind: 'command', text: `/${c[0]}`, aside: '' });
  let noKey = 0;
  for (const k of keys) {
    const key = k.value ?? k.default;
    if (!key || key === NO_KEY) {
      if (!k.game) noKey += 1;
      continue;
    }
    put(k.game ? GAME : short(k.owner), { id: `k:${k.name}`, kind: 'key', text: plain(k.label), aside: keyLabel(key) });
  }
  const order = (n: string) => (n === SERVER ? 0 : n === GAME ? 2 : 1);
  return {
    groups: [...groups].map(([name, rows]) => ({ name, rows })).sort((a, b) => order(a.name) - order(b.name) || a.name.localeCompare(b.name, 'ko')),
    noKey,
  };
}

export const asText = (title: string, groups: GuideGroup[]) =>
  [
    title,
    ...groups.map((g) => [`\n[${g.name}]`, ...g.rows.map((r) => (r.kind === 'key' && r.aside ? `${r.aside} : ${r.text}` : r.aside ? `${r.text}  (${r.aside})` : r.text))].join('\n')),
  ].join('\n') + '\n';

const LOOKS = {
  dark: { back: '#121411', card: '#20241e', line: '#343a31', text: '#ecede7', soft: '#a3a99c', accent: '#a9d68c', cap: '#343a31', capText: '#ecede7' },
  light: { back: '#f3f2ec', card: '#ffffff', line: '#dedfd7', text: '#1b1d19', soft: '#5d6258', accent: '#3f6a2c', cap: '#eceee6', capText: '#1b1d19' },
};
export type Look = keyof typeof LOOKS;

/** 안내 그림 (너비 1600, 높이는 내용만큼) */
export function draw(title: string, groups: GuideGroup[], look: Look): HTMLCanvasElement {
  const c = LOOKS[look];
  const face = getComputedStyle(document.documentElement).fontFamily;
  const canvas = document.createElement('canvas');
  const g = canvas.getContext('2d')!;
  const [W, PAD, GAP, ROW, HEAD, FOOT] = [1600, 56, 24, 44, 62, 16];
  const count = Math.min(3, Math.max(1, groups.length));
  const width = (W - PAD * 2 - GAP * (count - 1)) / count;
  const top = PAD + 92;
  // 짧은 줄부터 채운다
  const bottoms = Array<number>(count).fill(top);
  const placed = groups.map((group) => {
    const col = bottoms.indexOf(Math.min(...bottoms));
    const y = bottoms[col];
    const h = HEAD + group.rows.length * ROW + FOOT;
    bottoms[col] += h + GAP;
    return { group, x: PAD + col * (width + GAP), y, h };
  });
  canvas.width = W;
  canvas.height = Math.max(...bottoms) - GAP + PAD;
  const font = (size: number, weight = 500) => (g.font = `${weight} ${size}px ${face}`);
  const box = (x: number, y: number, w: number, h: number, r: number, fill: string, line?: string) => {
    g.beginPath();
    g.roundRect(x, y, w, h, r);
    g.fillStyle = fill;
    g.fill();
    if (line) {
      g.strokeStyle = line;
      g.stroke();
    }
  };
  /** 칸보다 길면 줄이고 … */
  const fit = (text: string, room: number) => {
    if (g.measureText(text).width <= room) return text;
    let s = text;
    while (s && g.measureText(`${s}…`).width > room) s = s.slice(0, -1);
    return `${s.trimEnd()}…`;
  };
  g.textBaseline = 'middle';
  g.fillStyle = c.back;
  g.fillRect(0, 0, W, canvas.height);
  font(46, 750);
  g.fillStyle = c.text;
  g.fillText(fit(title, W - PAD * 2), PAD, PAD + 30);
  for (const { group, x, y, h } of placed) {
    box(x, y, width, h, 22, c.card, c.line);
    font(23, 700);
    g.fillStyle = c.accent;
    g.fillText(fit(group.name, width - 48), x + 24, y + 36);
    group.rows.forEach((r, n) => {
      const mid = y + HEAD + n * ROW + ROW / 2;
      const right = x + width - 24;
      let used = 0;
      if (r.kind === 'key' && r.aside) {
        font(19, 650);
        used = Math.max(40, g.measureText(r.aside).width + 26);
        box(right - used, mid - 17, used, 34, 9, c.cap, c.line);
        g.fillStyle = c.capText;
        g.textAlign = 'center';
        g.fillText(r.aside, right - used / 2, mid + 1);
        g.textAlign = 'left';
      } else if (r.aside) {
        font(18);
        const aside = fit(r.aside, width * 0.5);
        used = g.measureText(aside).width;
        g.fillStyle = c.soft;
        g.fillText(aside, right - used, mid);
      }
      font(21, r.kind === 'command' ? 700 : 500);
      g.fillStyle = c.text;
      g.fillText(fit(r.text, width - 48 - used - 16), x + 24, mid);
    });
  }
  return canvas;
}

export const png = (canvas: HTMLCanvasElement) =>
  new Promise<Blob>((done, fail) => canvas.toBlob((b) => (b ? done(b) : fail(new Error('그림을 만들지 못했어요.'))), 'image/png'));
