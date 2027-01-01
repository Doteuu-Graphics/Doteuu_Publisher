// 여러 Modrinth 모드를 한 번에 넣기 (추천 모드·내 필수 모드가 함께 쓴다)
import { call, type Project } from './api';
import { app } from './state.svelte';

export interface Message {
  tone: 'ok' | 'warn';
  text: string;
}
export interface ToAdd {
  id: string;
  title: string;
  place?: 'both' | 'server' | null;
}
interface Result {
  project?: Project;
  added?: { name: string; dependency: boolean }[];
  skipped?: { name: string; reason: string }[];
  conflicts?: { name: string; with: string }[];
  needsConfirm?: boolean;
}

export async function addMods(projectId: string, list: ToAdd[], step: (text: string) => void): Promise<{ project: Project | null; messages: Message[]; failed: string[] }> {
  const names: string[] = [];
  const messages: Message[] = [];
  const failed: string[] = [];
  let project: Project | null = null;
  for (const [i, m] of list.entries()) {
    step(`${m.title} 넣는 중 (${i + 1}/${list.length})`);
    try {
      const r = await call<Result>('items.addModrinth', { projectId, modrinthId: m.id, place: m.place ?? null });
      if (r.needsConfirm) {
        messages.push({ tone: 'warn', text: `${m.title}: ${(r.conflicts ?? []).map((c) => c.with).join(', ')}와(과) 함께 쓸 수 없다고 해서 넣지 않았어요.` });
        failed.push(m.id);
        continue;
      }
      project = r.project ?? project;
      // 다음 모드를 넣는 사이에 고쳐도 방금 넣은 것이 빠지지 않게 바로 반영한다
      if (r.project && app.current?.id === r.project.id) app.replace(r.project);
      names.push(...(r.added ?? []).map((a) => a.name));
      for (const s of r.skipped ?? []) messages.push({ tone: 'warn', text: `${s.name}: ${s.reason}` });
    } catch (e) {
      failed.push(m.id);
      messages.push({ tone: 'warn', text: `${m.title}: ${e instanceof Error ? e.message : String(e)}` });
    }
  }
  step('');
  if (names.length) messages.unshift({ tone: 'ok', text: `넣었어요: ${names.join(', ')}` });
  return { project, messages, failed };
}
