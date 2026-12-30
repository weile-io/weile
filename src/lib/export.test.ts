import { createMemoryApi } from '../api/memory';
import type { BlockJson, DocumentData } from '../api/types';
import { exportAll, toMarkdown } from '../editor/exportAll';
import {
  baseName,
  buildExportFiles,
  exportFolderName,
  fileSafe,
  frontmatter,
  isoWithOffset,
  prepareBlocks,
  uniqueNames,
  zonedParts,
} from './export';

const text = (t: string) => ({ type: 'text', text: t, styles: {} });
const para = (id: string, content: unknown[], children: BlockJson[] = []): BlockJson => ({ id, type: 'paragraph', props: {}, content, children });
const doc = (over: Partial<DocumentData>): DocumentData => ({
  id: 'd',
  title: '',
  anchorAt: Date.UTC(2026, 11, 6, 13, 32),
  anchorTz: 'Europe/Berlin',
  snippet: '',
  tags: [],
  createdAt: 0,
  updatedAt: 0,
  deletedAt: null,
  openTasks: 0,
  nextDueAt: null,
  nextDueAllDay: false,
  kind: 'note',
  agentCreated: false,
  agentChangedAt: null,
  blocks: [],
  ...over,
});

describe('Zeit in der Zeitzone der Ankerzeit', () => {
  it('ISO mit Offset, Sommer/Winter und halbe Stunden', () => {
    expect(isoWithOffset(Date.UTC(2026, 11, 6, 13, 32), 'Europe/Berlin')).toBe('2026-12-06T14:32:00+01:00');
    expect(isoWithOffset(Date.UTC(2026, 6, 1, 12, 0), 'Europe/Berlin')).toBe('2026-07-01T14:00:00+02:00');
    expect(isoWithOffset(Date.UTC(2026, 11, 6, 3, 5, 9), 'America/New_York')).toBe('2026-12-05T22:05:09-05:00');
    expect(isoWithOffset(Date.UTC(2026, 11, 6, 0, 0), 'Asia/Kolkata')).toBe('2026-12-06T05:30:00+05:30');
  });

  it('ungültige Zeitzone fällt auf UTC zurück', () => {
    expect(isoWithOffset(Date.UTC(2026, 11, 6, 13, 32), 'Nicht/Da')).toBe('2026-12-06T13:32:00+00:00');
    expect(zonedParts(0, 'UTC').offsetMin).toBe(0);
  });
});

describe('Dateinamen', () => {
  it('entfernt problematische Zeichen und kürzt', () => {
    expect(fileSafe('a/b:c*?"<>|d')).toBe('a b c d');
    expect(fileSafe('  Ende...  ')).toBe('Ende');
    expect(fileSafe('x'.repeat(100))).toHaveLength(80);
    expect(fileSafe('Zeile\neins')).toBe('Zeile eins');
  });

  it('Basisname nach Ankerzeit (in deren Zone), mit oder ohne Titel', () => {
    expect(baseName(doc({ title: 'Wattturnier: Planung' }))).toBe('2026-12-06_1432_Wattturnier Planung');
    expect(baseName(doc({}))).toBe('2026-12-06_1432');
  });

  it('eindeutig, auch bei anderer Groß-/Kleinschreibung', () => {
    const names = uniqueNames([doc({ id: 'a', title: 'Plan' }), doc({ id: 'b', title: 'plan' }), doc({ id: 'c', title: 'Plan' })]);
    expect([...names.values()]).toEqual(['2026-12-06_1432_Plan', '2026-12-06_1432_plan_2', '2026-12-06_1432_Plan_3']);
  });

  it('Exportordner in lokaler Zeit', () => {
    expect(exportFolderName(new Date(2026, 11, 6, 9, 5).getTime())).toBe('weile-export-2026-12-06_0905');
  });
});

describe('Inhalt', () => {
  it('docLink → Wikilink auf die Exportdatei, tag → #tag, auch in Kindern und Tabellen', () => {
    const target = (id: string) => (id === 'x' ? { name: '2026-12-06_1432_Ziel', label: 'Ziel [alt] | neu' } : null);
    const blocks: BlockJson[] = [
      para('1', [text('siehe '), { type: 'docLink', props: { documentId: 'x' } }, text(' '), { type: 'tag', props: { name: 'idee' } }], [
        para('2', [{ type: 'docLink', props: { documentId: 'weg' } }]),
      ]),
      { id: '3', type: 'table', props: {}, content: { type: 'tableContent', rows: [{ cells: [[{ type: 'tag', props: { name: 't' } }]] }] }, children: [] },
    ];
    const out = prepareBlocks(blocks, target);
    expect(out[0].content).toEqual([text('siehe '), text('[[2026-12-06_1432_Ziel|Ziel alt neu]]'), text(' '), text('#idee')]);
    expect(out[0].children[0].content).toEqual([text('(gelöschtes Dokument)')]);
    expect(JSON.stringify(out[1].content)).toContain('"text":"#t"');
    expect(blocks[0].content).toHaveLength(4); // Original unverändert
  });

  it('due → 📅-Datum in der Zone der Fälligkeit, mit Uhrzeit nur wenn nicht ganztägig', () => {
    const at = Date.UTC(2026, 11, 7, 23, 30); // in Berlin schon der 8.12., 00:30
    const blocks: BlockJson[] = [
      para('1', [text('Preise '), { type: 'due', props: { at, allDay: true, tz: 'Europe/Berlin' } }]),
      para('2', [{ type: 'due', props: { at, allDay: false, tz: 'Europe/Berlin' } }, { type: 'due', props: { at: 0 } }]),
    ];
    const out = prepareBlocks(blocks, () => null);
    expect(out[0].content).toEqual([text('Preise '), text('📅 2026-12-08')]);
    expect(out[1].content).toEqual([text('📅 2026-12-08 00:30'), text('')]);
  });

  it('Frontmatter ist gültiges YAML mit ISO-Zeit und Tags', () => {
    expect(frontmatter(doc({ id: 'a1', title: 'Sag "Hallo"', tags: ['idee', 'verein'] }))).toBe(
      '---\nid: "a1"\ntitle: "Sag \\"Hallo\\""\nanchor_at: 2026-12-06T14:32:00+01:00\nanchor_tz: "Europe/Berlin"\ntags: ["idee","verein"]\n---\n',
    );
  });

  it('baut je Dokument eine Datei mit Frontmatter, Überschrift und verlinkten Namen', () => {
    const a = doc({ id: 'a', title: 'A', blocks: [para('1', [{ type: 'docLink', props: { documentId: 'b' } }])] });
    const b = doc({ id: 'b', anchorAt: a.anchorAt + 60_000, blocks: [para('2', [text('ohne Titel')])] });
    const files = buildExportFiles([a, b], (bs) => JSON.stringify(bs.map((x) => x.content)));
    expect(files.map((f) => f.name)).toEqual(['2026-12-06_1432_A', '2026-12-06_1433']);
    expect(files[0].markdown).toContain('# A\n\n');
    expect(files[0].markdown).toContain('[[2026-12-06_1433|2026-12-06_1433]]');
    expect(files[1].markdown).not.toContain('# ');
  });
});

describe('Markdown über BlockNote', () => {
  it('wandelt Überschriften, Listen und Checklisten um', () => {
    const md = toMarkdown([
      { id: 'h', type: 'heading', props: { level: 2 }, content: [text('Ziel')], children: [] },
      { id: 'l', type: 'bulletListItem', props: {}, content: [text('[[x|y]] #tag')], children: [] },
      { id: 'c', type: 'checkListItem', props: { checked: true }, content: [text('fertig')], children: [] },
    ]);
    expect(md).toContain('## Ziel');
    expect(md).toContain('* [[x|y]] #tag');
    expect(md).toContain('[x] fertig');
  });

  it('Anhänge (auch PDF und Textdatei) behalten im Markdown ihren Verweis attachment:…', () => {
    const h = 'ab'.repeat(32);
    const file = (id: string, type: string, name: string): BlockJson => ({ id, type, props: { url: `attachment:${h}`, name, caption: '' }, children: [] });
    const md = toMarkdown(prepareBlocks([file('1', 'image', 'Foto.jpg'), file('2', 'pdf', 'Bericht.pdf'), file('3', 'textFile', 'log.txt')], () => null));
    expect(md).toContain(`![Foto.jpg](attachment:${h})`);
    expect(md).toContain(`[Bericht.pdf](attachment:${h})`);
    expect(md).toContain(`[log.txt](attachment:${h})`);
  });

  it('gespeicherte Links werden Markdown-Links mit Beschreibung und Tags', () => {
    const web = (id: string, props: Record<string, string>): BlockJson => ({ id, type: 'bookmark', props, children: [] });
    const md = toMarkdown(
      prepareBlocks([web('1', { url: 'https://a.example/x', title: 'Alpha', description: 'Erster', tags: 'verein,rust' }), web('2', { url: 'https://b.example', title: '', description: '' })], () => null),
    );
    expect(md).toContain('[Alpha](https://a.example/x) – Erster #verein #rust');
    expect(md).toMatch(/<https:\/\/b\.example>|\[https:\/\/b\.example\]\(https:\/\/b\.example\)|https:\/\/b\.example/);
  });

  it('exportAll: alle lebenden Dokumente, Ordnername aus der Zeit', async () => {
    let t = Date.UTC(2026, 11, 6, 13, 0);
    const api = createMemoryApi(() => t);
    const a = await api.createDocument('Europe/Berlin', t);
    const b = await api.createDocument('Europe/Berlin', t + 60_000);
    await api.setTitle(a.id, 'Erstes');
    await api.saveDocument(a.id, [para('1', [text('Hallo '), { type: 'docLink', props: { documentId: b.id } }])]);
    const gone = await api.createDocument('Europe/Berlin', t);
    await api.trash(gone.id);
    t += 1000;
    const result = await exportAll(api, new Date(2026, 11, 6, 15, 7).getTime());
    expect(result).toMatch(/Browser-Vorschau/);
    expect(api.exports).toHaveLength(1);
    const { folder, files } = api.exports[0];
    expect(folder).toBe('weile-export-2026-12-06_1507');
    expect(files.map((f) => f.id).sort()).toEqual([a.id, b.id].sort());
    const md = files.find((f) => f.id === a.id)!.markdown;
    expect(md).toMatch(/^---\nid: /);
    expect(md).toContain('# Erstes');
    expect(md).toContain('Hallo [[2026-12-06_1401|2026-12-06_1401]]');
  });
});
