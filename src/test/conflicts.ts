// Konflikte in der In-Memory-API herstellen: dort geändert, hier ohne davon zu wissen auch.
import type { BlockJson, PersonData } from '../api/types';
import { completePerson, personData } from '../lib/people';
import type { MemoryApi } from './editor';

/** `there`: die Blöcke von „Laptop“, `here`: die von diesem Gerät; `null` heißt gelöscht. Was gleich blieb, bleibt weg. */
export async function clash(api: MemoryApi, id: string, there: Record<string, BlockJson | null>, here: Record<string, BlockJson | null>, device = 'Laptop') {
  const { heads, blocks } = await api.getDocument(id);
  const change = (by: Record<string, BlockJson | null>) => {
    const map = (bs: BlockJson[]): BlockJson[] =>
      bs.flatMap((b) => {
        const children = map(b.children ?? []);
        if (!(b.id in by)) return [{ ...b, children }];
        const own = by[b.id];
        return own ? [{ ...own, children }] : children;
      });
    return map(blocks);
  };
  const flat = (bs: BlockJson[]): BlockJson[] => bs.flatMap((b) => [b, ...flat(b.children ?? [])]);
  const entry = (k: string) => ({ id: k, heads: heads.blocks[k], before: { ...flat(blocks).find((b) => b.id === k)!, children: [] } });
  api.testing.foreignEdit(id, change(there), device);
  await api.saveDocument(id, change(here), {
    meta: heads.meta,
    structure: null,
    edited: Object.keys(here).filter((k) => here[k]).map(entry),
    removed: Object.keys(here).filter((k) => !here[k]).map(entry),
  });
}

export async function titleClash(api: MemoryApi, id: string, there: string, here: string, device = 'Laptop') {
  const { heads, title } = await api.getDocument(id);
  api.testing.foreignTitle(id, there, device);
  await api.setTitle(id, here, { before: title, heads: heads.meta });
}

/** Eine neue Person (oder `existing`), an der beide etwas geändert haben. */
export async function personClash(api: MemoryApi, there: Partial<PersonData>, here: Partial<PersonData>, device = 'Laptop', existing?: string) {
  const id = existing ?? (await api.createPerson(completePerson({ firstName: 'Anna', lastName: 'Berger' }))).id;
  const shown = await api.getPerson(id);
  api.testing.foreignPerson(id, there, device);
  await api.updatePerson(id, { ...personData(shown), ...here }, { before: personData(shown), heads: shown.heads });
  return id;
}
