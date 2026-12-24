// Löschfragen in Worten und wie sie ausgingen: auf einem Gerät endgültig gelöscht, auf einem anderen bearbeitet.
import type { PurgeQuestionView, SyncObject, WeileApi } from '../api/types';
import { t } from '../i18n';
import { flushAll, isPending } from './pendingSaves';

/** Statt einer Antwort. */
export const unsavedText = () =>
  t('Deine letzte Eingabe ließ sich nicht speichern. Damit sie nicht verloren geht, kannst du erst wählen, wenn das Speichern wieder gelingt.');

export const questionTitle = ({ question: { title, target } }: PurgeQuestionView) => title.trim() || (target.kind === 'person' ? t('Person ohne Namen') : t('Notiz ohne Titel'));

const upper = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

/** „hier, dort und auf Mac“: wo es bearbeitet wurde. */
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

/** Wer gelöscht und wer bearbeitet hat; jedes Gerät einmal. */
export function questionText(view: PurgeQuestionView): string {
  const [title, device, where] = [questionTitle(view), view.deletedBy, editedWhere(view)];
  if (device !== null && !view.editedBy.includes(null)) return t('„{title}“ wurde auf {device} endgültig gelöscht und {where} bearbeitet.', { title, device, where });
  const deleted = device === null ? t('„{title}“ hast du hier endgültig gelöscht.', { title }) : t('„{title}“ wurde auf {device} endgültig gelöscht.', { title, device });
  return `${deleted} ${upper(t('{where} wurde es seitdem bearbeitet.', { where }))}`;
}

/** Was „Behalten“ bewirkt. */
export function keepText({ question: { target, presentHere } }: PurgeQuestionView): string {
  if (target.kind === 'person')
    return presentHere
      ? t('Behältst du die Person, steht sie danach wieder auf allen Geräten.')
      : t('Auf diesem Gerät ist die Person nicht zu sehen. Behältst du sie, steht sie danach wieder auf allen Geräten.');
  return presentHere
    ? t('Behältst du die Notiz, steht sie danach wieder auf allen Geräten.')
    : t('Auf diesem Gerät ist die Notiz nicht zu sehen. Behältst du sie, steht sie danach wieder auf allen Geräten.');
}

/** Die Rückfrage vor dem Löschen. */
export const purgeText = ({ question: { target } }: PurgeQuestionView) =>
  target.kind === 'person'
    ? t('Das löscht die Person auf allen Geräten, samt Historie, auch Änderungen, die hier noch nicht angekommen sind.')
    : t('Das löscht die Notiz auf allen Geräten, samt Historie, auch Änderungen, die hier noch nicht angekommen sind.');

// ------------------------------------------------------------------------------------------------ Antworten

/** Antworten aus diesem Fenster, je Löschung. */
const own = new WeakMap<WeileApi, Map<string, boolean>>();

/**
 * Beantwortet genau das, was `view` zeigt. `save` speichert vor dem Löschen Ungespeichertes: Es zählt als Änderung, also
 * wird neu gefragt. Gelingt es nicht (`false`), wird nicht gelöscht.
 */
export async function answerQuestion(api: WeileApi, view: PurgeQuestionView, keep: boolean, save: () => Promise<boolean>): Promise<void> {
  if (!keep && !(await save())) throw new Error(unsavedText());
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

/** `save` dort, wo die Notiz selbst nicht offen ist: Eben kann sie es noch gewesen sein. */
export const saveBefore = async ({ id }: SyncObject) => {
  await flushAll();
  return !isPending(`doc:${id}`, `title:${id}`);
};

/** `null`: lässt sich nicht sagen. War es hier nicht zu sehen, kann „Behalten“ gelten und die Übertragung noch fehlen. */
export async function wasKept(api: WeileApi, { question: { target, deletionUid, presentHere } }: PurgeQuestionView): Promise<boolean | null> {
  const mine = own.get(api)?.get(deletionUid);
  if (mine !== undefined) return mine;
  try {
    await (target.kind === 'person' ? api.getPerson(target.id) : api.getDocument(target.id));
    return true;
  } catch (e) {
    return presentHere && /Nicht gefunden: |Not found: /.test(String(e)) ? false : null;
  }
}
