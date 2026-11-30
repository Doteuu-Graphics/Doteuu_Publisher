// Modrinth 본문·변경 내역(마크다운)과 카테고리 아이콘(SVG)을 안전하게 그리기.
// 받은 HTML은 모두 DOMPurify로 거르고, 링크는 앱 안에서 열지 않고 시스템 브라우저로 연다.
import { marked } from 'marked';
import DOMPurify from 'dompurify';
import { openUrl } from './api';

export function markdown(text: string | null | undefined): string {
  const html = marked.parse(text ?? '', { async: false, gfm: true, breaks: false }) as string;
  return DOMPurify.sanitize(html, { USE_PROFILES: { html: true }, FORBID_TAGS: ['style', 'form', 'input'] });
}

export function svgIcon(text: string | null | undefined): string {
  return DOMPurify.sanitize(text ?? '', { USE_PROFILES: { svg: true, svgFilters: true } });
}

/** 마크다운 안의 링크를 누르면: 앱 화면이 바뀌지 않게 막고 https만 브라우저로 */
export function linkClicks(e: MouseEvent) {
  const a = (e.target as HTMLElement | null)?.closest('a');
  if (!a) return;
  e.preventDefault();
  const href = a.getAttribute('href') ?? '';
  if (href.startsWith('https://')) openUrl(href);
}
