// 줄 단위 비교: 바뀐 곳과 앞뒤 두 줄만 보여 준다
export interface DiffLine {
  kind: 'same' | 'add' | 'del' | 'gap';
  text: string;
}

const MAX_CELLS = 4_000_000;
const AROUND = 2;

export function diffLines(before: string, after: string): DiffLine[] {
  const a = before.split('\n');
  const b = after.split('\n');
  let pre = 0;
  while (pre < a.length && pre < b.length && a[pre] === b[pre]) pre++;
  let suf = 0;
  while (suf < a.length - pre && suf < b.length - pre && a[a.length - 1 - suf] === b[b.length - 1 - suf]) suf++;
  const x = a.slice(pre, a.length - suf);
  const y = b.slice(pre, b.length - suf);
  const all: DiffLine[] = a.slice(0, pre).map((text) => ({ kind: 'same', text }));
  if (x.length * y.length > MAX_CELLS) {
    all.push(...x.map((text) => ({ kind: 'del', text }) as const), ...y.map((text) => ({ kind: 'add', text }) as const));
  } else {
    const w = y.length + 1;
    const t = new Uint32Array((x.length + 1) * w);
    for (let i = x.length - 1; i >= 0; i--)
      for (let j = y.length - 1; j >= 0; j--)
        t[i * w + j] = x[i] === y[j] ? t[(i + 1) * w + j + 1] + 1 : Math.max(t[(i + 1) * w + j], t[i * w + j + 1]);
    let i = 0;
    let j = 0;
    while (i < x.length || j < y.length) {
      if (i < x.length && j < y.length && x[i] === y[j]) {
        all.push({ kind: 'same', text: x[i++] });
        j++;
      } else if (i < x.length && (j >= y.length || t[(i + 1) * w + j] >= t[i * w + j + 1])) all.push({ kind: 'del', text: x[i++] });
      else all.push({ kind: 'add', text: y[j++] });
    }
  }
  all.push(...a.slice(a.length - suf).map((text) => ({ kind: 'same', text }) as const));

  const near = new Uint8Array(all.length);
  all.forEach((l, i) => {
    if (l.kind !== 'same') near.fill(1, Math.max(0, i - AROUND), i + AROUND + 1);
  });
  const out: DiffLine[] = [];
  all.forEach((l, i) => {
    if (near[i]) out.push(l);
    else if (out.length > 0 && out[out.length - 1].kind !== 'gap') out.push({ kind: 'gap', text: '' });
  });
  if (out[out.length - 1]?.kind === 'gap') out.pop();
  return out;
}
