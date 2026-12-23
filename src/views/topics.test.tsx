import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { BlockJson } from '../api/types';
import { App } from '../App';
import { baseName, frontmatter } from '../lib/export';
import { HOUR } from '../lib/time';

vi.mock('../editor/Editor', () => ({
  Editor: (props: { documentId: string }) => <div data-testid="editor">editor:{props.documentId}</div>,
}));

const BASE = new Date(2026, 11, 6, 14, 0).getTime();
const text = (t: string) => ({ type: 'text', text: t, styles: {} });
const p = (id: string, ...content: unknown[]): BlockJson => ({ id, type: 'paragraph', props: {}, content, children: [] });
const link = (documentId: string) => ({ type: 'docLink', props: { documentId } });

async function world() {
  let now = BASE;
  const api = createMemoryApi(() => now);
  const topic = await api.createTopic('Europe/Berlin', '  Projekt Halle ');
  await api.saveDocument(topic.id, [p('t', text('Ziel: neue Halle bis Mai'))]);
  const empty = await api.createTopic('Europe/Berlin', 'Verein');
  now = BASE + HOUR;
  const note = await api.createDocument('Europe/Berlin', BASE + 2 * HOUR);
  await api.setTitle(note.id, 'Besprechung');
  await api.saveDocument(note.id, [p('n', text('Halle besprochen, siehe '), link(topic.id))]);
  now = BASE + 3 * HOUR;
  return { api, topic: topic.id, empty: empty.id, note: note.id, setNow: (t: number) => (now = t) };
}

describe('In-Memory-API: Themen', () => {
  it('Themen stehen nicht in der Timeline, aber in Suche und @-Vorschlägen zuerst', async () => {
    const { api, topic, note } = await world();
    expect((await api.listDocuments()).map((m) => m.id)).toEqual([note]);
    const hits = await api.search('halle');
    expect(hits.map((h) => h.id)).toEqual([topic, note]);
    expect((await api.suggestDocuments('halle', BASE, undefined)).map((m) => m.id)).toEqual([topic, note]);
    expect(await api.near(topic, 24 * HOUR)).toEqual([]);
    expect(await api.near(note, 24 * HOUR)).toEqual([]);
  });

  it('listTopics zählt verlinkende Notizen und sortiert nach letzter Aktivität', async () => {
    const { api } = await world();
    const topics = await api.listTopics();
    expect(topics.map((t) => [t.title, t.mentions, t.lastMentionAt])).toEqual([
      ['Projekt Halle', 1, BASE + 2 * HOUR],
      ['Verein', 0, null],
    ]);
    expect(topics[0].kind).toBe('topic');
  });

  it('setKind wandelt um und behält die Ankerzeit', async () => {
    const { api, note } = await world();
    const anchor = (await api.getDocument(note)).anchorAt;
    const m = await api.setKind(note, 'topic');
    expect(m).toMatchObject({ kind: 'topic', anchorAt: anchor });
    expect(await api.listDocuments()).toEqual([]);
    expect((await api.setKind(note, 'note')).kind).toBe('note');
    await api.trash(note);
    await expect(api.setKind(note, 'topic')).rejects.toThrow(/Papierkorb/);
  });
});

describe('Export: Themen', () => {
  it('heißen Thema_Titel statt Datum_Titel und tragen kind im Frontmatter', async () => {
    const { api, topic, note } = await world();
    const t = await api.getDocument(topic);
    expect(baseName(t)).toBe('Thema_Projekt Halle');
    expect(baseName({ ...t, title: '' })).toBe('Thema');
    expect(baseName(await api.getDocument(note))).toMatch(/^2026-12-06_\d{4}_Besprechung$/);
    expect(frontmatter(t)).toContain('kind: "topic"');
    expect(frontmatter(await api.getDocument(note))).not.toContain('kind:');
  });
});

describe('Themen in der Oberfläche', () => {
  it('Reiter „Themen“ listet Themen mit Erwähnungen; Enter legt ein neues an und öffnet es', async () => {
    const { api } = await world();
    render(<App api={api} now={() => BASE + 3 * HOUR} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Themen' }));
    expect(await screen.findByRole('heading', { name: 'Themen' })).toBeInTheDocument();
    const entry = await screen.findByRole('button', { name: /Projekt Halle/ });
    expect(entry).toHaveTextContent('1 Notiz, zuletzt');
    expect(screen.getByRole('button', { name: /Verein/ })).toHaveTextContent('in keiner Notiz verlinkt');

    const field = screen.getByRole('searchbox', { name: 'Themen suchen' });
    fireEvent.change(field, { target: { value: 'hall' } });
    expect(screen.queryByRole('button', { name: /Verein/ })).toBeNull();
    expect(screen.getByRole('button', { name: 'Neues Thema „hall“ anlegen' })).toBeInTheDocument();

    fireEvent.change(field, { target: { value: 'Schützenfest' } });
    expect(screen.getByText('Keine passenden Themen.')).toBeInTheDocument();
    await act(async () => {
      fireEvent.keyDown(field, { key: 'Enter' });
    });
    expect(await screen.findByDisplayValue('Schützenfest')).toBeInTheDocument();
    expect(screen.getByText('Thema', { selector: '.wl-kind' })).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole('button', { name: 'Themen' })).toHaveAttribute('aria-current', 'page'));
    expect((await api.listTopics()).map((t) => t.title)).toContain('Schützenfest');
  });

  it('Thema zeigt „Notizen zum Thema“ statt „Zeitlich nah“; Schließen führt zu den Themen', async () => {
    const { api } = await world();
    render(<App api={api} now={() => BASE + 3 * HOUR} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Themen' }));
    fireEvent.click(await screen.findByRole('button', { name: /Projekt Halle/ }));
    const side = await screen.findByRole('complementary', { name: 'Kontext' });
    await waitFor(() => expect(within(side).getByText('Besprechung')).toBeInTheDocument());
    expect(within(side).getByRole('heading', { name: 'Notizen zum Thema' })).toBeInTheDocument();
    expect(within(side).queryByRole('heading', { name: 'Zeitlich nah' })).toBeNull();
    expect(screen.getByPlaceholderText('Name des Themas')).toHaveValue('Projekt Halle');
    expect(screen.queryByRole('button', { name: 'Ankerzeit ändern' })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: /Schließen/ }));
    expect(await screen.findByRole('heading', { name: 'Themen' })).toBeInTheDocument();
  });

  it('Notiz in Thema umwandeln: verschwindet aus der Timeline, steht unter Themen', async () => {
    const { api } = await world();
    render(<App api={api} now={() => BASE + 3 * HOUR} />);
    fireEvent.click(await screen.findByRole('button', { name: /Besprechung/ }));
    expect(await screen.findByRole('button', { name: 'Timeline' })).toHaveAttribute('aria-current', 'page');
    fireEvent.click(await screen.findByRole('button', { name: 'Weitere Aktionen für dieses Dokument' }));
    await act(async () => {
      fireEvent.click(screen.getByRole('menuitem', { name: 'In Thema umwandeln (ohne Zeitpunkt)' }));
    });
    expect(await screen.findByText('Thema', { selector: '.wl-kind' })).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole('button', { name: 'Themen' })).toHaveAttribute('aria-current', 'page'));
    fireEvent.click(screen.getByRole('button', { name: 'Timeline' }));
    await screen.findByRole('searchbox', { name: 'Suchen' }).catch(() => null);
    expect(screen.queryByRole('button', { name: /Besprechung/ })).toBeNull();
  });

  it('Suche in der Timeline zeigt Themen über den Notizen', async () => {
    const { api } = await world();
    render(<App api={api} now={() => BASE + 3 * HOUR} />);
    const search = await screen.findByRole('searchbox', { name: 'Suchen' });
    fireEvent.change(search, { target: { value: 'halle' } });
    await screen.findByText('2 Treffer');
    const items = screen.getAllByRole('listitem').map((li) => li.textContent ?? '');
    const topicAt = items.findIndex((x) => x.startsWith('Thema') && x.includes('Projekt Halle'));
    const noteAt = items.findIndex((x) => x.includes('Besprechung'));
    expect(items).toContain('Themen');
    expect(topicAt).toBeGreaterThanOrEqual(0);
    expect(topicAt).toBeLessThan(noteAt);
  });
});
