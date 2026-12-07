import { DAY, HOUR, MINUTE, startOfDay } from '../lib/time';
import type { BlockJson, ContextApi } from './types';

let n = 0;
const id = () => `demo-block-${++n}`;
const text = (t: string) => ({ type: 'text', text: t, styles: {} });
const p = (...content: unknown[]): BlockJson => ({ id: id(), type: 'paragraph', props: {}, content, children: [] });
const h = (t: string): BlockJson => ({ id: id(), type: 'heading', props: { level: 2 }, content: [text(t)], children: [] });
const li = (t: string): BlockJson => ({ id: id(), type: 'bulletListItem', props: {}, content: [text(t)], children: [] });
const todo = (t: string, checked = false, ...extra: unknown[]): BlockJson => ({
  id: id(),
  type: 'checkListItem',
  props: { checked },
  content: [text(t), ...extra],
  children: [],
});
const due = (at: number, allDay = true) => ({ type: 'due', props: { at, allDay, tz: 'Europe/Berlin' } });
const tag = (name: string) => ({ type: 'tag', props: { name } });
const link = (documentId: string) => ({ type: 'docLink', props: { documentId } });

/** Beispieldaten für die Browser-Vorschau (nicht in der Desktop-App). */
export async function seedDemo(api: ContextApi, now: number, setClock: (t: number | null) => void = () => {}): Promise<void> {
  const today = startOfDay(now);
  const tz = 'Europe/Berlin';
  const mk = async (at: number, title: string, blocks: BlockJson[]) => {
    setClock(at);
    const m = await api.createDocument(tz, at);
    if (title) await api.setTitle(m.id, title);
    if (blocks.length) await api.saveDocument(m.id, blocks);
    return m.id;
  };
  const ideas = await mk(today + 9 * HOUR + 20 * MINUTE, '', [
    p(text('Kontext = was war zur gleichen Zeit? Zeit als Ordnung statt Ordner. '), tag('context'), text(' '), tag('idee')),
  ]);
  const plan = await mk(today - DAY + 19 * HOUR + 40 * MINUTE, 'Wattturnier Planung', [
    h('Offene Punkte'),
    todo('Preise besorgen ', false, due(today + DAY)),
    todo('Spielplan drucken ', false, due(today - DAY)),
    todo('Halle reservieren', true),
    p(tag('verein')),
  ]);
  await mk(today + 11 * HOUR + 5 * MINUTE, 'Telefonat Verein', [
    p(text('Anmeldeschluss klären, Tische zählen. Weiter in '), link(plan), text(' '), tag('verein')),
  ]);
  // Architektur: drei Bearbeitungsstände für die Historie, parallel zur Ideen-Sammlung.
  const goal = h('Ziel');
  const intro = p(text('Desktop-App, bei der der Zeitpunkt der Bezugspunkt ist.'));
  const stack = li('Tauri + Rust + SQLite');
  const editorItem = li('Blok als Editor');
  const start = today + 14 * HOUR + 32 * MINUTE;
  const arch = await mk(start, 'Architektur context', [goal, intro]);
  setClock(start + 19 * MINUTE);
  await api.saveDocument(arch, [goal, intro, stack, editorItem]);
  setClock(start + 30 * MINUTE);
  await api.saveDocument(ideas, [
    p(text('Kontext = was war zur gleichen Zeit? Zeit als Ordnung statt Ordner. '), tag('context'), text(' '), tag('idee')),
    p(text('Umsetzung siehe '), link(arch)),
  ]);
  setClock(start + 33 * MINUTE);
  await api.saveDocument(arch, [
    goal,
    { ...intro, content: [text('Desktop-App, bei der der Zeitpunkt der Bezugspunkt ist. Ideen in '), link(ideas), text(' '), tag('projekt')] },
    stack,
    { ...editorItem, content: [text('BlockNote als Editor')] },
    li('Timeline als Startansicht, Kontext-Seitenleiste im Dokument'),
  ]);
  await mk(today - DAY + 8 * HOUR + 10 * MINUTE, 'Einkauf', [todo('Kaffee ', false, due(today + 17 * HOUR, false)), todo('Spielkarten')]);
  await mk(today - 4 * DAY + 10 * HOUR, 'Meeting Team', [p(text('Prioritäten für Dezember besprochen. '), tag('projekt'))]);
  setClock(null);
}
