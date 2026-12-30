import { emptyPerson } from '../lib/people';
import { DAY, HOUR, MINUTE, startOfDay } from '../lib/time';
import type { MemoryApiExtras } from './memory';
import type { BlockJson, WeileApi } from './types';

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
const status = (value: string) => ({ type: 'status', props: { value } });
const tag = (name: string) => ({ type: 'tag', props: { name } });
const link = (documentId: string) => ({ type: 'docLink', props: { documentId } });
const web = (url: string, title: string, description: string, tags = ''): BlockJson => ({ id: id(), type: 'bookmark', props: { url, title, description, tags }, children: [] });
const who = (personId: string) => ({ type: 'personMention', props: { personId } });

/** Beispieldaten für die Browser-Vorschau (nicht in der Desktop-App). */
export async function seedDemo(api: WeileApi, now: number, setClock: (t: number | null) => void = () => {}): Promise<void> {
  const today = startOfDay(now);
  const tz = 'Europe/Berlin';
  const mk = async (at: number, title: string, blocks: BlockJson[]) => {
    setClock(at);
    const m = await api.createDocument(tz, at);
    if (title) await api.setTitle(m.id, title);
    if (blocks.length) await api.saveDocument(m.id, blocks);
    return m.id;
  };
  setClock(today - 10 * DAY);
  const anna = await api.createPerson({
    ...emptyPerson(),
    firstName: 'Anna',
    lastName: 'Berger',
    company: 'Brauerei Seewald',
    department: 'Einkauf',
    jobTitle: 'Teamleitung',
    emails: [{ label: 'Arbeit', value: 'anna.berger@example.org' }],
    phones: [{ label: 'Mobil', value: '+49 170 0000000' }],
  });
  const sepp = await api.createPerson({
    ...emptyPerson(),
    firstName: 'Sepp',
    lastName: 'Huber',
    company: 'Schützenverein',
    department: 'Vorstand',
    jobTitle: 'Kassier',
    birthday: '--03-14',
  });
  await api.createPerson({ ...emptyPerson(), prefix: 'Dr.', firstName: 'Lea', lastName: 'Novak', company: 'Brauerei Seewald', department: 'Vertrieb' });
  const ideas = await mk(today + 9 * HOUR + 20 * MINUTE, '', [
    p(text('Kontext = was war zur gleichen Zeit? Zeit als Ordnung statt Ordner. '), tag('weile'), text(' '), tag('idee')),
  ]);
  // Thema (ohne Zeitpunkt): was allgemein zum Turnier gilt; Notizen verweisen darauf.
  setClock(today - 20 * DAY);
  const turnier = (await api.createTopic(tz, 'Wattturnier')).id;
  await api.saveDocument(turnier, [
    p(text('Jährliches Turnier des Schützenvereins, immer am letzten Samstag im Januar. '), tag('verein')),
    h('Ablauf'),
    li('Anmeldung bis 10. Januar, Startgeld 10 €'),
    li('Preise stiftet der Verein, Freibier die Brauerei'),
    todo('Sponsoren für nächstes Jahr anfragen'),
    web('https://de.wikipedia.org/wiki/Watten', 'Watten – Wikipedia', '', 'verein'),
  ]);
  const plan = await mk(today - DAY + 19 * HOUR + 40 * MINUTE, 'Wattturnier Planung', [
    p(text('Zu '), link(turnier)),
    h('Offene Punkte'),
    todo('Preise besorgen ', false, due(today + DAY)),
    todo('Spielplan drucken ', false, due(today - DAY), text(' '), status('inProgress')),
    todo('Halle reservieren', true),
    p(tag('verein')),
  ]);
  await mk(today + 11 * HOUR + 5 * MINUTE, 'Telefonat Verein', [
    p(text('Mit '), who(sepp.id), text(': Anmeldeschluss klären, Tische zählen. Weiter in '), link(plan), text(' '), tag('verein')),
  ]);
  // Architektur: drei Bearbeitungsstände für die Historie, parallel zur Ideen-Sammlung.
  const goal = h('Ziel');
  const intro = p(text('Desktop-App, bei der der Zeitpunkt der Bezugspunkt ist.'));
  const stack = li('Tauri + Rust + SQLite');
  const editorItem = li('Blok als Editor');
  const start = today + 14 * HOUR + 32 * MINUTE;
  const arch = await mk(start, 'Architektur Weile', [goal, intro]);
  setClock(start + 19 * MINUTE);
  await api.saveDocument(arch, [goal, intro, stack, editorItem]);
  setClock(start + 30 * MINUTE);
  await api.saveDocument(ideas, [
    p(text('Kontext = was war zur gleichen Zeit? Zeit als Ordnung statt Ordner. '), tag('weile'), text(' '), tag('idee')),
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
  await mk(today - DAY + 8 * HOUR + 10 * MINUTE, 'Einkauf', [todo('Kaffee ', false, due(today + 17 * HOUR, false)), todo('Spielkarten ', false, status('pending'))]);
  await mk(today - 4 * DAY + 10 * HOUR, 'Meeting Team', [p(text('Prioritäten für Dezember besprochen mit '), who(anna.id), text('. '), tag('projekt'))]);
  await mk(today - DAY + 16 * HOUR, 'Preise Wattturnier', [p(who(sepp.id), text(' fragt bei '), who(anna.id), text(' nach Freibier für '), link(turnier), text('.'))]);
  // Firmenwechsel nach den Notizen: Seitenleiste zeigt „damals: …“.
  setClock(today - DAY + 18 * HOUR);
  await api.updatePerson(anna.id, { ...(await api.getPerson(anna.id)), department: 'Vertrieb' });
  setClock(null);
}

/** Beispiel-Kalender für die Browser-Vorschau (dort lässt sich keine ICS-Adresse abrufen). */
export function seedDemoCalendar(api: Pick<MemoryApiExtras, 'putCalendar'>, now: number): void {
  const today = startOfDay(now);
  const ev = (uid: string, start: number, minutes: number, summary: string, location = '', attendees: { name: string; email: string }[] = []) => ({
    uid,
    instance: 0,
    startAt: start,
    endAt: start + minutes * MINUTE,
    allDay: false,
    tz: 'Europe/Berlin',
    summary,
    location,
    description: '',
    attendees,
  });
  api.putCalendar('Arbeit', [
    ev('demo-jourfixe', today + 14 * HOUR, 45, 'Jour fixe Vertrieb', 'Raum 2', [
      { name: 'Anna Berger', email: 'anna.berger@example.org' },
      { name: 'Max Muster', email: 'max.muster@example.org' },
    ]),
    ev('demo-vorstand', today + DAY + 19 * HOUR, 90, 'Vorstandssitzung Schützenverein', 'Vereinsheim', [{ name: 'Huber, Sepp', email: 'sepp@example.org' }]),
    ev('demo-review', today - 2 * DAY + 11 * HOUR, 60, 'Review Prototyp'),
    { ...ev('demo-urlaub', today + 3 * DAY, 0, 'Brückentag'), allDay: true, endAt: today + 4 * DAY, tz: '' },
  ]);
}
