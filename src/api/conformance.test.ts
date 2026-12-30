// Spielt die gemeinsamen Szenarien aus testdata/conformance.json gegen den In-Memory-Mock durch.
// Dieselben Szenarien laufen in crates/weile-core/tests/conformance.rs gegen den Rust-Kern: So
// fällt auf, wenn der Mock anders sucht, sortiert oder filtert als die App.
import file from '../../testdata/conformance.json';
import type { BlockJson, DocumentMeta, LinkEdit, TaskStatus, WeileApi } from './types';
import { createMemoryApi } from './memory';

const TZ = 'Europe/Berlin';
const START = 1_000_000_000_000;

// Bewusst lose: Das JSON beschreibt viele verschiedene Schritte.
type Step = Record<string, unknown> & { op: string };

class Run {
  now = START;
  api: WeileApi = createMemoryApi(() => this.now);
  ids = new Map<string, string>();
  names = new Map<string, string>();

  id(step: Step, key = 'doc'): string {
    const name = step[key] as string;
    const id = this.ids.get(name);
    if (!id) throw new Error(`unbekannter Name ${name}`);
    return id;
  }

  name = (id: string) => this.names.get(id) ?? id;
  docNames = (metas: DocumentMeta[]) => metas.map((m) => this.name(m.id));

  remember(step: Step, id: string) {
    this.ids.set(step.as as string, id);
    this.names.set(id, step.as as string);
  }

  /** `"$name"` in Blöcken durch die ID ersetzen. */
  resolve(v: unknown): unknown {
    if (typeof v === 'string' && v.startsWith('$')) return this.ids.get(v.slice(1));
    if (Array.isArray(v)) return v.map((x) => this.resolve(x));
    if (v && typeof v === 'object') return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, this.resolve(x)]));
    return v;
  }

  /** Führt einen Schritt aus; liefert das Ergebnis bei abfragenden Schritten. */
  async step(step: Step): Promise<unknown> {
    const api = this.api;
    switch (step.op) {
      case 'createDocument':
        this.remember(step, (await api.createDocument(TZ, step.anchorAt as number | undefined)).id);
        return undefined;
      case 'createTopic':
        this.remember(step, (await api.createTopic(TZ, step.title as string)).id);
        return undefined;
      case 'createCanvas':
        this.remember(step, (await api.createCanvas(TZ)).id);
        return undefined;
      case 'setTitle':
        await api.setTitle(this.id(step), step.title as string);
        return undefined;
      case 'saveDocument':
        await api.saveDocument(this.id(step), this.resolve(step.blocks) as BlockJson[]);
        return undefined;
      case 'trash':
        await api.trash(this.id(step));
        return undefined;
      case 'restore':
        await api.restore(this.id(step));
        return undefined;
      case 'setTaskStatus':
        await api.setTaskStatus(this.id(step), step.block as string, step.status as TaskStatus);
        return undefined;
      case 'search':
        return this.docNames(await api.search(step.query as string));
      case 'listDocuments': {
        const opts = { from: step.from, to: step.to, tag: step.tag } as { from?: number; to?: number; tag?: string };
        return this.docNames(await api.listDocuments(opts));
      }
      case 'allTags':
        return api.allTags();
      case 'listTasks':
        return (await api.listTasks(step.includeDone as boolean)).map((t) => ({
          doc: this.name(t.documentId),
          block: t.blockId,
          text: t.text,
          checked: t.checked,
          status: t.status,
        }));
      case 'listTopics':
        return (await api.listTopics()).map((t) => ({ doc: this.name(t.id), mentions: t.mentions, lastMentionAt: t.lastMentionAt }));
      case 'listLinks':
        return (await api.listLinks()).map(({ documentId, blockId, document: _d, ...l }) => ({ doc: this.name(documentId), block: blockId, ...l }));
      case 'linkCollection':
        return this.name((await api.linkCollection(TZ, step.title as string)).id);
      case 'editLink':
        await api.editLink(this.id(step), step.block as string, step.link as LinkEdit);
        return undefined;
      case 'deleteLink':
        await api.deleteLink(this.id(step), step.block as string);
        return undefined;
      case 'backlinks':
        return this.docNames(await api.backlinks(this.id(step)));
      default:
        throw new Error(`unbekannter Schritt ${step.op}`);
    }
  }
}

const sorted = (v: unknown[]) => v.map((x) => JSON.stringify(x)).sort();

describe('gemeinsame Szenarien (wie im Rust-Kern)', () => {
  for (const scenario of file.scenarios) {
    it(scenario.name, async () => {
      const run = new Run();
      for (const [i, step] of (scenario.steps as Step[]).entries()) {
        run.now += 1000;
        const actual = await run.step(step);
        if (actual === undefined) continue;
        const where = `Schritt ${i + 1} (${step.op})`;
        if ('expect' in step) expect(actual, where).toEqual(step.expect);
        else if ('expectSet' in step) expect(sorted(actual as unknown[]), where).toEqual(sorted(step.expectSet as unknown[]));
        else throw new Error(`${where} ohne Erwartung`);
      }
    });
  }
});
