// Löschfragen in Worten und wie sie ausgingen: auf einem Gerät endgültig gelöscht, auf einem anderen bearbeitet.
import type { PurgeQuestionView, SyncObject, WeileApi } from '../api/types';
import { t } from '../i18n';
import { flushAll, lostTexts } from './pendingSaves';

/** Statt einer Antwort. */
export const unsavedText = () =>
  t('Deine letzte Eingabe ließ sich nicht speichern. Damit sie nicht verloren geht, kannst du erst wählen, wenn das Speichern wieder gelingt.');

export const objectTitle = (title: string, kind: SyncObject['kind']) => title.trim() || (kind === 'person' ? t('Person ohne Namen') : t('Notiz ohne Titel'));
export const questionTitle = ({ question: { title, target } }: PurgeQuestionView) => objectTitle(title, target.kind);

/** „hier, dort und auf Mac“: wo es geändert wurde. */
function editedWhere({ question, deletedBy, editedBy }: PurgeQuestionView): string {
  // Zwei verschiedene Geräte können gleich heißen, etwa zwei unbekannte.
  const same = question.editedBy.includes(question.deletedBy);
  const places = editedBy.map((name) => {
    if (name === null) return t('hier');
    if (name === deletedBy) return same ? t('dort') : t('auf einem weiteren Gerät');
    return t('auf {device}', { device: name });
  });
  const last = places.pop()!;
  return places.length ? t('{places} und {last}', { places: places.join(', '), last }) : last;
}

/** Wer gelöscht und wer geändert hat; jedes Gerät einmal. Was zuerst war, weiß die App nicht. */
export function questionText(view: PurgeQuestionView): string {
  const [title, device, where] = [questionTitle(view), view.deletedBy, editedWhere(view)];
  return device === null
    ? t('„{title}“ hast du hier endgültig gelöscht. Unabhängig davon wurde {where} etwas geändert.', { title, where })
    : t('„{title}“ wurde auf {device} endgültig gelöscht. Unabhängig davon wurde {where} etwas geändert.', { title, device, where });
}

/** Was „Behalten“ bewirkt. `trashed`: Hier liegt sie im Papierkorb. Ist sie hier nicht zu sehen, weiß das niemand. */
export function keepText({ question: { target, presentHere } }: PurgeQuestionView, trashed: boolean): string {
  const person = target.kind === 'person';
  if (!presentHere)
    return person
      ? t('Auf diesem Gerät ist die Person nicht zu sehen. Behältst du sie, bleibt sie auf allen Geräten erhalten.')
      : t('Auf diesem Gerät ist die Notiz nicht zu sehen. Behältst du sie, bleibt sie auf allen Geräten erhalten.');
  if (trashed)
    return person
      ? t('Behältst du die Person, bleibt sie auf allen Geräten im Papierkorb erhalten.')
      : t('Behältst du die Notiz, bleibt sie auf allen Geräten im Papierkorb erhalten.');
  return person ? t('Behältst du die Person, bleibt sie auf allen Geräten erhalten.') : t('Behältst du die Notiz, bleibt sie auf allen Geräten erhalten.');
}

/** Die Rückfrage vor dem Löschen. */
export const purgeText = ({ question: { target } }: PurgeQuestionView) =>
  target.kind === 'person'
    ? t('Das löscht die Person auf allen Geräten, samt Historie, womöglich auch Änderungen, die hier noch nicht angekommen sind.')
    : t('Das löscht die Notiz auf allen Geräten, samt Historie, womöglich auch Änderungen, die hier noch nicht angekommen sind.');

// ------------------------------------------------------------------------------------------------ Antworten

/** Antworten aus diesem Fenster, je Löschung. */
const own = new WeakMap<WeileApi, Map<string, boolean>>();

/**
 * Beantwortet genau das, was `view` zeigt. `save` speichert vor dem Löschen Ungespeichertes: Es zählt als Änderung, also
 * wird neu gefragt. Gelingt es nicht (`false`) oder steht von früher noch Text nur hier, wird nicht gelöscht.
 */
export async function answerQuestion(api: WeileApi, view: PurgeQuestionView, keep: boolean, save: () => Promise<boolean>): Promise<void> {
  if (!keep && (!(await save()) || lostTexts(view.question.target.id).length)) throw new Error(unsavedText());
  const uid = view.question.deletionUid;
  const mine = own.get(api) ?? new Map<string, boolean>();
  own.set(api, mine.set(uid, keep)); // das Ereignis kann vor der Antwort kommen
  try {
    await api.syncAnswerQuestion(view, keep);
  } catch (e) {
    mine.delete(uid);
    throw e;
  }
}

/** `save` dort, wo die Notiz selbst nicht offen ist: Eben kann sie es noch gewesen sein. Was scheitert, steht in `lostTexts`. */
export const saveBefore = async () => {
  await flushAll();
  return true;
};

const read = (api: WeileApi, { kind, id }: SyncObject) => (kind === 'person' ? api.getPerson(id) : api.getDocument(id));

export const isTrashed = async (api: WeileApi, target: SyncObject) => (await read(api, target)).deletedAt !== null;

export const NOT_FOUND = /Nicht gefunden: |Not found: /;

/** `null`: lässt sich nicht sagen. War es hier nicht zu sehen, kann „Behalten“ gelten und die Übertragung noch fehlen. */
export async function wasKept(api: WeileApi, { question: { target, deletionUid, presentHere } }: PurgeQuestionView): Promise<boolean | null> {
  const mine = own.get(api)?.get(deletionUid);
  if (mine !== undefined) return mine;
  try {
    await read(api, target);
    return true;
  } catch (e) {
    return presentHere && NOT_FOUND.test(String(e)) ? false : null;
  }
}
