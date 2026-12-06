import { DAY, HOUR, MINUTE, startOfDay } from '../lib/time';
import type { BlockJson, ContextApi } from './types';

let n = 0;
const id = () => `demo-block-${++n}`;
const text = (t: string) => ({ type: 'text', text: t, styles: {} });
const p = (...content: unknown[]): BlockJson => ({ id: id(), type: 'paragraph', props: {}, content, children: [] });
const h = (t: string): BlockJson => ({ id: id(), type: 'heading', props: { level: 2 }, content: [text(t)], children: [] });
const li = (t: string): BlockJson => ({ id: id(), type: 'bulletListItem', props: {}, content: [text(t)], children: [] });
const tag = (name: string) => ({ type: 'tag', props: { name } });
const link = (documentId: string) => ({ type: 'docLink', props: { documentId } });

/** Beispieldaten für die Browser-Vorschau (nicht in der Desktop-App). */
export async function seedDemo(api: ContextApi, now: number): Promise<void> {
  const today = startOfDay(now);
  const tz = 'Europe/Berlin';
  const mk = async (at: number, title: string, blocks: BlockJson[]) => {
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
    li('Preise besorgen'),
    li('Spielplan drucken'),
    p(tag('verein')),
  ]);
  await mk(today + 11 * HOUR + 5 * MINUTE, 'Telefonat Verein', [
    p(text('Anmeldeschluss klären, Tische zählen. Weiter in '), link(plan), text(' '), tag('verein')),
  ]);
  await mk(today + 14 * HOUR + 32 * MINUTE, 'Architektur context', [
    h('Ziel'),
    p(text('Desktop-App, bei der der Zeitpunkt der Bezugspunkt ist. Ideen in '), link(ideas), text(' '), tag('projekt')),
    li('Tauri + Rust + SQLite'),
    li('BlockNote als Editor'),
  ]);
  await mk(today - DAY + 8 * HOUR + 10 * MINUTE, 'Einkauf', [li('Kaffee'), li('Spielkarten')]);
  await mk(today - 4 * DAY + 10 * HOUR, 'Meeting Team', [p(text('Prioritäten für Dezember besprochen. '), tag('projekt'))]);
}
