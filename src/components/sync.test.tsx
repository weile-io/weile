// Koppeln, Beitreten und Wieder verbinden in der Oberfläche, Zeichen in der Kopfzeile, Hinweis an offenen
// Notizen und die ersetzte Bibliothek.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { useEffect, useRef } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMemoryApi } from '../api/memory';
import type { BlockJson, SyncConnected, SyncPairing, SyncStatus, WeileApi } from '../api/types';
import { App } from '../App';
import { DocWindow } from '../DocWindow';
import { setLang } from '../i18n';
import { clearLost, markFailed, markPending, markSaved, registerFlusher, registerUnsaved } from '../lib/pendingSaves';
import { HOUR, MINUTE } from '../lib/time';
import { appMenu } from '../test/menu';
import { peer, syncError, syncOff, syncStatus } from '../test/sync';
import { LibraryView } from '../views/LibraryView';
import { BackupSettings } from './BackupSettings';

const para = (text: string): BlockJson => ({ id: 'p1', type: 'paragraph', props: {}, content: [{ type: 'text', text, styles: {} }], children: [] });

interface FakeEditor {
  api: WeileApi;
  documentId: string;
  initialBlocks: BlockJson[];
  onError?: (m: string) => void;
  onStored?: (blocks: BlockJson[]) => void;
  onLost?: (text: string) => void;
  unsavedRef?: { current: (() => string | null) | null };
}

// Ein Textfeld mit den Zusagen des echten Editors: meldet sich zum Speichern an, sagt, was offen ist, und
// speichert beim Schließen.
vi.mock('../editor/Editor', () => ({
  Editor: (props: FakeEditor) => {
    const field = useRef<HTMLTextAreaElement>(null);
    const dirty = useRef(false);
    const p = useRef(props);
    p.current = props;
    const first = (props.initialBlocks[0]?.content as { text: string }[] | undefined)?.[0]?.text ?? '';
    const last = useRef(first);
    useEffect(() => {
      let gone = false;
      const key = `doc:${props.documentId}`;
      const save = async () => {
        if (!dirty.current) return;
        dirty.current = false;
        const [text, blocks] = [last.current, [para(last.current)]];
        try {
          await p.current.api.saveDocument(props.documentId, blocks);
          p.current.onStored?.(blocks);
          markSaved(key);
        } catch (e) {
          dirty.current = true;
          if (gone) p.current.onLost?.(text);
          markFailed(key);
          p.current.onError?.(`Speichern fehlgeschlagen: ${String(e)}`);
        }
      };
      if (p.current.unsavedRef) p.current.unsavedRef.current = () => (dirty.current ? last.current : null);
      const off = registerFlusher(save);
      return () => {
        gone = true;
        off();
        void save();
      };
    }, [props.documentId]);
    return (
      <textarea
        ref={field}
        aria-label={`Text ${props.documentId}`}
        defaultValue={first}
        onChange={(e) => {
          last.current = e.target.value;
          dirty.current = true;
          markPending(`doc:${props.documentId}`);
        }}
      />
    );
  },
}));

const NOW = new Date(2026, 11, 22, 14, 0).getTime();
const mac = { deviceId: 'dev-mac', name: 'Mac', sameLibrary: false, paired: false };
const again = { ...mac, sameLibrary: true };
const code = (over: Partial<SyncPairing> = {}): SyncPairing => ({ code: '012345', name: 'Mac', confirmed: false, incoming: false, joining: true, ...over });

const button = (name: string | RegExp) => screen.getByRole('button', { name });
const noButton = (name: string | RegExp) => expect(screen.queryByRole('button', { name })).toBeNull();
const click = async (name: string | RegExp) => {
  await act(async () => {
    fireEvent.click(button(name));
  });
};
const dialog = () => screen.getByRole('dialog');
const page = () => document.querySelector('.wl-app')!;

/** App mit der Ansicht „Sync“; `connect` hält `syncConnect` an, bis der Test es beendet. */
async function app(status: SyncStatus | null, prepare: (api: ReturnType<typeof createMemoryApi>) => unknown = () => {}) {
  const api = createMemoryApi(() => NOW);
  api.putSync(status);
  await prepare(api);
  let finish: { done: (c: SyncConnected) => void; fail: (e: unknown) => void } | null = null;
  const connect = vi.fn((..._: Parameters<WeileApi['syncConnect']>) => new Promise<SyncConnected>((done, fail) => (finish = { done, fail })));
  api.syncConnect = connect;
  const reload = vi.fn();
  render(<App api={api} now={() => NOW} reload={reload} />);
  if (status?.available) {
    await appMenu('Sync');
    await screen.findByRole('heading', { level: 1, name: 'Sync' });
  }
  const end = (how: 'done' | 'fail', value: unknown) => act(async () => (finish![how] as (v: unknown) => void)(value));
  return { api, connect, reload, end, put: (s: Partial<SyncStatus>) => act(async () => api.putSync({ ...status!, ...s })) };
}

/** Bis kurz vor „Weiter“ im Beitritt zu „Mac“. */
async function toJoin(status: Partial<SyncStatus> = {}) {
  const a = await app(syncStatus({ found: [mac], documents: 1234, ...status }));
  await click('Mit einem Gerät verbinden …');
  await click(/^Mac/);
  return a;
}

async function joining(status: Partial<SyncStatus> = {}) {
  const a = await toJoin(status);
  fireEvent.click(screen.getByRole('checkbox', { name: 'Verstanden' }));
  await click('Weiter');
  await waitFor(() => expect(a.connect).toHaveBeenCalledTimes(1));
  return a;
}

beforeEach(() => sessionStorage.clear());
afterEach(() => {
  cleanup();
  clearLost();
  setLang('de');
});

describe('Gerät wählen und Folgen bestätigen', () => {
  it('join_needs_the_checkbox: nennt beide Geräte, wessen Notizen bleiben und wie viele ersetzt werden', async () => {
    const { connect } = await toJoin();
    expect(dialog()).toHaveAccessibleName('Bibliothek von „Mac“ übernehmen?');
    const [there, here] = [...dialog().querySelectorAll('dl > div')];
    expect(there).toHaveTextContent('„Mac“Die Notizen bleiben.');
    expect(here).toHaveTextContent('„Büro-PC“ (dieses Gerät)1.234 Notizen werden ersetzt.');
    expect(dialog().textContent!.match(/1\.234/g)).toHaveLength(1);
    expect(dialog()).toHaveTextContent('Die Bibliothek von „Mac“ tritt an die Stelle der hiesigen');
    expect(dialog()).toHaveTextContent('Sicherung „vor Sync“');
    expect(dialog()).toHaveTextContent('nach 30 Tagen gelöscht');
    // Der Ausweg bei falscher Richtung.
    expect(dialog()).toHaveTextContent('hier „Gerät hinzufügen“, auf „Mac“ „Mit einem Gerät verbinden …“');
    expect(button('Weiter')).toBeDisabled();
    fireEvent.click(screen.getByRole('checkbox', { name: 'Verstanden' }));
    expect(connect).not.toHaveBeenCalled();
    await click('Weiter');
    await waitFor(() => expect(connect).toHaveBeenCalledWith({ kind: 'found', deviceId: 'dev-mac' }, 'join', 1234));
  });

  it('ohne Notizen: dieselben Angaben, keine Schreckensmeldung', async () => {
    await toJoin({ documents: 0 });
    expect(dialog()).toHaveTextContent('Hier gibt es noch keine Notizen.');
    expect(dialog()).toHaveTextContent('Die Bibliothek von „Mac“ tritt an die Stelle der hiesigen');
    expect(dialog()).toHaveTextContent('Sicherung „vor Sync“');
    expect(dialog().querySelector('.wl-connect__replaced')).toBeNull();
    expect(within(dialog()).queryByRole('checkbox')).toBeNull();
    expect(button('Weiter')).toBeEnabled();
  });

  it('gleiche Bibliothek: nur „Wieder verbinden“ als Hauptweg', async () => {
    const { connect, end } = await app(syncStatus({ found: [again] }));
    await click('Mit einem Gerät verbinden …');
    await click(/^Mac/);
    expect(dialog()).toHaveTextContent('Beide Stände werden zusammengeführt, ersetzt wird nichts');
    expect(within(dialog()).queryByRole('checkbox')).toBeNull();
    noButton('Weiter');
    // Beitreten gibt es nur für eine alte Kopie, zugeklappt.
    expect(screen.getByText('Neu beitreten …').closest('details')).not.toHaveAttribute('open');
    await click('Wieder verbinden');
    await waitFor(() => expect(connect).toHaveBeenCalledWith({ kind: 'found', deviceId: 'dev-mac' }, 'reconnect', undefined));
    await end('done', { joined: false, formerPeers: [], warning: null });
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.getByText('Mit „Mac“ verbunden. Beide Stände werden jetzt zusammengeführt.')).toBeInTheDocument();
  });

  it('„Wieder verbinden …“ an der Karte springt zu diesem Gerät', async () => {
    const lost = peer({ connected: false, problem: 'refused_there', lastSeen: NOW - HOUR });
    const { put } = await app(syncStatus({ peers: [lost], found: [again] }));
    await click('Wieder verbinden …');
    expect(dialog()).toHaveAccessibleName('Wieder mit „Mac“ verbinden');
    await click('Abbrechen');
    // Inzwischen mit einer anderen Bibliothek: erklären statt stillschweigend beitreten.
    await put({ found: [mac] });
    await click('Wieder verbinden …');
    expect(dialog()).toHaveTextContent('„Mac“ hat eine andere Bibliothek');
    await click('Beitreten …');
    expect(button('Weiter')).toBeDisabled();
    await click('Abbrechen');
    // Nicht im Netz: wählen oder Adresse.
    await put({ found: [] });
    await click('Wieder verbinden …');
    expect(dialog()).toHaveTextContent('„Mac“ hat neu angefangen oder ist gerade nicht im Netz');
    expect(screen.getByRole('radio', { name: /^Wieder verbinden/ })).toBeChecked();
  });

  it('von Hand: Vorgabe ist Beitreten, eine falsche Adresse steht am Feld', async () => {
    const { connect, end } = await app(syncStatus({ found: [] }));
    await click('Mit einem Gerät verbinden …');
    expect(screen.getByRole('radio', { name: /^Beitreten/ })).toBeChecked();
    fireEvent.change(screen.getByLabelText('Adresse des anderen Geräts'), { target: { value: ' 192.168.1 ' } });
    await click('Weiter');
    expect(dialog()).toHaveTextContent('Bibliothek von „192.168.1“');
    fireEvent.click(screen.getByRole('checkbox', { name: 'Verstanden' }));
    await click('Weiter');
    await waitFor(() => expect(connect).toHaveBeenCalledWith({ kind: 'address', text: '192.168.1' }, 'join', 12));
    await end('fail', syncError('bad_address', 'Das ist keine Adresse.'));
    expect(screen.getByRole('alert')).toHaveTextContent('Das ist keine Adresse.');
    expect(screen.getByLabelText('Adresse des anderen Geräts')).toBeInvalid();
    expect(screen.getByLabelText('Adresse des anderen Geräts')).toHaveValue(' 192.168.1 ');
  });

  it('Adresse und Weg bleiben, auch wenn ein Gerät auftaucht oder niemand antwortet', async () => {
    const { put, end } = await app(syncStatus({ found: [] }));
    await click('Mit einem Gerät verbinden …');
    fireEvent.change(screen.getByLabelText('Adresse des anderen Geräts'), { target: { value: '10.0.0.7' } });
    fireEvent.click(screen.getByRole('radio', { name: /^Wieder verbinden/ }));
    const kept = () => {
      expect(screen.getByLabelText('Adresse des anderen Geräts')).toHaveValue('10.0.0.7');
      expect(screen.getByRole('radio', { name: /^Wieder verbinden/ })).toBeChecked();
      expect(screen.getByLabelText('Adresse des anderen Geräts').closest('details')).toHaveAttribute('open');
    };
    await put({ found: [mac] });
    kept();
    await click('Weiter');
    await click('Wieder verbinden');
    await end('fail', syncError('unreachable', 'roh'));
    await click('Adresse ändern');
    kept();
  });

  it('zählt die Notizen frisch: Eine alte 0 lässt die Warnung nicht verschwinden', async () => {
    const { api, connect } = await app(syncStatus({ found: [mac], documents: 0 }));
    // Seit dem letzten Ereignis kamen drei dazu.
    let answer: (s: SyncStatus) => void = () => {};
    api.syncStatus = vi.fn(() => new Promise<SyncStatus>((ok) => (answer = ok)));
    await click('Mit einem Gerät verbinden …');
    expect(api.syncStatus).toHaveBeenCalledTimes(1);
    await click(/^Mac/);
    expect(dialog()).toHaveTextContent('werden gezählt');
    noButton('Weiter');
    const now = syncStatus({ found: [mac], documents: 3 });
    // Gesperrt: Die Zahl ist von früher und zählt nicht.
    await act(async () => answer({ ...now, documents: 0, generation: null }));
    expect(dialog()).toHaveTextContent('werden gezählt');
    await waitFor(() => expect(api.syncStatus).toHaveBeenCalledTimes(3));
    await act(async () => answer(now));
    expect(dialog()).toHaveTextContent('3 Notizen werden ersetzt.');
    expect(button('Weiter')).toBeDisabled();
    fireEvent.click(screen.getByRole('checkbox', { name: 'Verstanden' }));
    await click('Weiter');
    expect(connect).toHaveBeenCalledWith(expect.anything(), 'join', 3);
  });

  it('lässt sich die Zahl nicht lesen, gibt es keine Bestätigung', async () => {
    const { api } = await app(syncStatus({ found: [mac] }));
    await click('Mit einem Gerät verbinden …');
    const read = api.syncStatus;
    api.syncStatus = async () => Promise.reject(new Error('kaputt'));
    await click(/^Mac/);
    expect(screen.getByRole('alert')).toHaveTextContent('nicht zählen: kaputt');
    noButton('Weiter');
    api.syncStatus = read;
    await click('Erneut versuchen');
    expect(dialog()).toHaveTextContent('12 Notizen werden ersetzt.');
  });

  it('kamen seit der Bestätigung Notizen dazu, wird mit der neuen Zahl noch einmal gefragt', async () => {
    const { put, end, connect } = await joining();
    await put({ documents: 1240 });
    await end('fail', syncError('more_notes', 'roh'));
    expect(screen.getByRole('alert')).toHaveTextContent('Notizen dazugekommen');
    expect(dialog()).toHaveTextContent('1.240 Notizen werden ersetzt.');
    expect(screen.getByRole('checkbox', { name: 'Verstanden' })).not.toBeChecked();
    fireEvent.click(screen.getByRole('checkbox', { name: 'Verstanden' }));
    await click('Weiter');
    expect(connect).toHaveBeenLastCalledWith(expect.anything(), 'join', 1240);
  });

  it('ein schon verbundenes Gerät steht nicht zur Wahl', async () => {
    await app(syncStatus({ peers: [peer({ lastSync: NOW })], found: [{ ...again, paired: true }, { ...mac, deviceId: 'dev-nas', name: 'NAS' }] }));
    await click('Mit einem Gerät verbinden …');
    expect(within(dialog()).getAllByRole('listitem')).toHaveLength(1);
    expect(button(/^NAS/)).toBeInTheDocument();
  });

  it('Esc schließt vor dem Start, der Fokus geht zurück auf den Knopf', async () => {
    await app(syncStatus({ found: [mac] }));
    button('Mit einem Gerät verbinden …').focus();
    await click('Mit einem Gerät verbinden …');
    expect(screen.getByRole('heading', { name: 'Mit einem Gerät verbinden' })).toHaveFocus();
    await click(/^Mac/); // auch über mehrere Schritte
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' });
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(button('Mit einem Gerät verbinden …')).toHaveFocus();
    expect(screen.getByRole('heading', { level: 1, name: 'Sync' })).toBeInTheDocument();
  });
});

describe('Code vergleichen', () => {
  it('enter_does_not_confirm_the_code: kein Knopf hat den Fokus', async () => {
    const { api, put } = await app(syncStatus());
    await put({ pairing: code({ incoming: true }) });
    expect(dialog()).toHaveAccessibleName('Steht auf „Mac“ derselbe Code?');
    expect(screen.getByRole('img', { name: 'Code 0 1 2 3 4 5' })).toHaveTextContent('012 345');
    const heading = screen.getByRole('heading', { name: 'Steht auf „Mac“ derselbe Code?' });
    expect(heading).toHaveFocus();
    fireEvent.keyDown(heading, { key: 'Enter' });
    fireEvent.keyDown(heading, { key: 'Escape' });
    expect(api.calls).toEqual([]);
    expect(dialog()).toBeInTheDocument();
    await click('Stimmt überein');
    expect(api.calls).toEqual(['syncAnswerPairing:true']);
  });

  it.each([
    [{ incoming: true, joining: true }, 'Die Notizen hier bleiben, die auf „Mac“ werden ersetzt.'],
    [{ incoming: true, joining: false }, 'Ersetzt wird nichts.'],
    [{ incoming: false, joining: true }, 'Danach werden die 1.234 Notizen auf diesem Gerät durch die Bibliothek von „Mac“ ersetzt.'],
  ])('sagt noch einmal die Richtung: %j', async (over, text) => {
    await app(syncStatus({ documents: 1234, pairing: code(over) }));
    expect(dialog()).toHaveTextContent(text);
  });

  it('erscheint in jeder Ansicht, über einer geschriebenen Notiz', async () => {
    const { api } = await app(syncStatus(), (x) => x.createTopic('Europe/Berlin', 'Garten'));
    fireEvent.click(button('Themen'));
    fireEvent.click(await screen.findByText('Garten'));
    const text = await screen.findByLabelText(/^Text /);
    fireEvent.change(text, { target: { value: 'halber Satz' } });
    text.focus();
    await act(async () => api.putSync(syncStatus({ pairing: code({ incoming: true }) })));
    expect(dialog()).toHaveTextContent('012 345');
    expect(page()).toHaveAttribute('inert');
    await act(async () => api.endPairing({ name: 'Mac', result: 'paired' }));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(page()).not.toHaveAttribute('inert');
    expect(text).toHaveValue('halber Satz');
    expect(text).toHaveFocus();
    expect(screen.getByText('„Mac“ ist jetzt mit diesem Gerät verbunden.')).toBeInTheDocument();
  });

  it('„ist jetzt verbunden“ geht, wenn das Gerät wieder weg ist oder ein neuer Versuch beginnt', async () => {
    const incoming = syncStatus({ pairing: code({ incoming: true }) });
    const { api, put } = await app(incoming);
    const notice = () => screen.queryByText('„Mac“ ist jetzt mit diesem Gerät verbunden.');
    await act(async () => api.endPairing({ name: 'Mac', result: 'paired' }));
    expect(notice()).toBeInTheDocument(); // noch nicht in der Liste
    await put({ pairing: null, peers: [peer()] });
    expect(notice()).toBeInTheDocument();
    // Dort beim Laden abgebrochen: Der Eintrag verschwindet wieder.
    await put({ pairing: null, peers: [] });
    expect(notice()).toBeNull();

    await put({ pairing: code({ incoming: true }) });
    await act(async () => api.endPairing({ name: 'Mac', result: 'cancelled' }));
    expect(screen.getByText(/Auf „Mac“ wurde abgebrochen/)).toBeInTheDocument();
    await put({ pairing: code({ incoming: true, code: '999999' }) });
    expect(screen.queryByText(/Auf „Mac“ wurde abgebrochen/)).toBeNull();
  });

  it.each([
    ['cancelled', 'Auf „Mac“ wurde abgebrochen.'],
    ['timed_out', 'nicht innerhalb von zwei Minuten'],
    ['declined', 'Abgebrochen. „Mac“ wurde nicht verbunden.'],
  ] as const)('endet dort oder mit der Zeit: %s', async (result, text) => {
    const { api } = await app(syncStatus({ pairing: code({ incoming: true }) }));
    await act(async () => api.endPairing({ name: 'Mac', result }));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.getByText(new RegExp(text.replace(/[.„“]/g, '.')))).toBeInTheDocument();
  });

  it('ein geschlossener Code blitzt am Ende nicht wieder auf', async () => {
    const { api } = await app(syncStatus({ pairing: code({ incoming: true, confirmed: true }) }));
    await click('Schließen');
    // Der neue Zustand ist noch unterwegs, der Ausgang schon da.
    let answer: (s: SyncStatus) => void = () => {};
    api.syncStatus = () => new Promise((ok) => (answer = ok));
    await act(async () => api.endPairing({ name: 'Mac', result: 'paired' }));
    expect(screen.queryByRole('dialog')).toBeNull();
    await act(async () => answer(syncStatus()));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(page()).not.toHaveAttribute('inert');
  });

  it('kommt die Antwort nicht an, steht das da, und es geht noch einmal', async () => {
    const { api } = await app(syncStatus({ pairing: code({ incoming: true }) }));
    api.syncAnswerPairing = vi.fn(async () => Promise.reject(new Error('weg')));
    await click('Stimmt überein');
    expect(screen.getByRole('alert')).toHaveTextContent('Die Antwort kam nicht an. Bitte noch einmal: weg');
    expect(button('Stimmt überein')).toBeEnabled();
  });

  it('nach der Bestätigung bleibt der Code zum Vergleichen stehen', async () => {
    const { put } = await app(syncStatus({ pairing: code({ incoming: true, confirmed: true }) }));
    expect(dialog()).toHaveTextContent('012 345');
    expect(dialog()).toHaveTextContent('Jetzt fehlt noch die Bestätigung auf „Mac“');
    noButton('Stimmt überein');
    await click('Schließen');
    expect(screen.queryByRole('dialog')).toBeNull();
    await put({ pairing: code({ code: '999000', incoming: true }) });
    expect(dialog()).toHaveTextContent('999 000');
  });
});

describe('Beitritt läuft', () => {
  it('erst speichern, dann beginnen; gesperrt ist schon davor', async () => {
    const { connect } = await toJoin();
    let saved: () => void = () => {};
    const off = registerFlusher(() => {
      expect(page()).toHaveAttribute('inert');
      return new Promise<void>((ok) => (saved = ok));
    });
    fireEvent.click(screen.getByRole('checkbox', { name: 'Verstanden' }));
    await click('Weiter');
    expect(dialog()).toHaveTextContent('Verbindet …');
    expect(connect).not.toHaveBeenCalled();
    await act(async () => saved());
    expect(connect).toHaveBeenCalledTimes(1);
    off();
  });

  it('scheitert das Speichern, beginnt nichts, und der Text lässt sich kopieren', async () => {
    const { connect } = await toJoin();
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } });
    let text: { title: string; text: string } | null = { title: 'Steuer', text: 'Belege suchen' };
    const off = registerUnsaved(() => text);
    fireEvent.click(screen.getByRole('checkbox', { name: 'Verstanden' }));
    await click('Weiter');
    expect(screen.getByRole('alert')).toHaveTextContent('Ein Text ließ sich nicht speichern');
    expect(connect).not.toHaveBeenCalled();
    await click('Text kopieren');
    expect(writeText).toHaveBeenCalledWith('Steuer\n\nBelege suchen');
    text = null;
    await click('Erneut versuchen');
    expect(connect).toHaveBeenCalledTimes(1);
    off();
  });

  it('cancel_is_gone_while_replacing: Fortschritt nach Abschnitten', async () => {
    const { put, api } = await joining();
    expect(dialog()).toHaveTextContent('Verbindet …');
    await put({ busy: true, joining: { phase: 'snapshot', done: 0, total: 0 } });
    expect(dialog()).toHaveTextContent('bereitet seine Bibliothek vor');
    await put({ busy: true, joining: { phase: 'snapshot', done: 12 * 1024 * 1024, total: 40 * 1024 * 1024 } });
    expect(dialog()).toHaveTextContent('Wird geladen: 12 MB von 40 MB');
    expect(screen.getByRole('progressbar')).toHaveAttribute('value', String(12 * 1024 * 1024));
    expect(button('Abbrechen')).toBeEnabled();
    await put({ busy: true, joining: { phase: 'replacing' } });
    expect(dialog()).toHaveTextContent('Das lässt sich nicht mehr abbrechen');
    noButton('Abbrechen');
    fireEvent.keyDown(document.activeElement!, { key: 'Escape' });
    expect(dialog()).toBeInTheDocument();
    await put({ busy: true, joining: { phase: 'attachments', left: 3, done: 25 * 1024 * 1024, total: 210 * 1024 * 1024 } });
    expect(dialog()).toHaveTextContent('Noch 3 Anhänge werden geladen: 25 MB von 210 MB');
    expect(screen.getByRole('progressbar')).toHaveAttribute('value', String(25 * 1024 * 1024));
    noButton('Abbrechen');
    expect(api.calls).toEqual([]);
  });

  it('kein Tippen, keine Kürzel, keine Schnellnotiz, kein Ziehen; Beenden geht', async () => {
    const { api } = await app(syncStatus({ found: [mac] }), (x) => (x.backgroundStatus = async () => ({ enabled: true, asked: true })));
    await click('Mit einem Gerät verbinden …');
    expect(page()).toHaveAttribute('inert');
    fireEvent.keyDown(window, { key: 'n', ctrlKey: true });
    fireEvent.keyDown(window, { key: 'N', ctrlKey: true, shiftKey: true });
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    fireEvent.keyDown(window, { key: ',', ctrlKey: true });
    fireEvent.keyDown(window, { key: 'Escape' });
    act(() => api.triggerQuickNote(NOW));
    act(() => api.triggerQuickTask(NOW));
    act(() => api.emit('open-tasks'));
    const file = new File(['x'], 'plan.txt');
    fireEvent.drop(window, { dataTransfer: { files: [file], types: ['Files'] } });
    await act(async () => {});
    expect(await api.listDocuments()).toEqual([]);
    expect(screen.getAllByRole('dialog')).toHaveLength(1);
    expect(screen.getByRole('heading', { level: 1, name: 'Sync' })).toBeInTheDocument();
    fireEvent.keyDown(window, { key: 'q', ctrlKey: true });
    expect(api.calls).toContain('requestQuit');
    act(() => api.emit('background-ask'));
    expect(screen.getByRole('alertdialog', { name: 'Im Hintergrund weiterlaufen?' }).closest('[inert]')).toBeNull();
  });

  it('danach lädt die App neu und sagt einmal, was geschehen ist', async () => {
    const { put, end, reload } = await joining({ peers: [peer({ deviceId: 'dev-nas', name: 'NAS', lastSync: NOW })] });
    await put({ pairing: code({ name: 'MacBook' }) });
    await end('done', { joined: true, formerPeers: ['NAS', 'Laptop'], warning: null });
    expect(reload).toHaveBeenCalledTimes(1);
    // Gesperrt, bis die Seite weg ist.
    expect(page()).toHaveAttribute('inert');
    expect(dialog()).toHaveTextContent('Weile lädt neu');

    cleanup(); // neu geladen
    const next = await app(syncStatus());
    const notice = screen.getByText(/hat die Bibliothek von „MacBook“ übernommen/);
    expect(notice).toHaveTextContent('unter „Backups“ als „vor Sync“ und bleibt dort 30 Tage');
    expect(notice).toHaveTextContent('In der Geräteliste von NAS, Laptop steht noch ein alter Eintrag dieses Geräts');
    next.api.emit('backup-warning' as never); // andere Meldungen verdrängen ihn nicht
    expect(notice).toBeInTheDocument();
    // Beginnt ein neuer Versuch, ist er überholt; bloßes Öffnen des Dialogs genügt nicht.
    await next.put({ found: [again] });
    await click('Mit einem Gerät verbinden …');
    await click(/^Mac/);
    expect(screen.getByText(/hat die Bibliothek von „MacBook“ übernommen/)).toBeInTheDocument();
    await click('Wieder verbinden');
    expect(screen.queryByText(/hat die Bibliothek von/)).toBeNull();
    cleanup();
    await app(syncStatus());
    expect(screen.queryByText(/hat die Bibliothek von/)).toBeNull();
  });

  it('nach einem Neuladen des Fensters mittendrin bleibt es gesperrt', async () => {
    await app(null, (api) => api.putSync(syncStatus({ busy: true, joining: { phase: 'replacing' } })));
    await waitFor(() => expect(dialog()).toHaveTextContent('wird gesichert und ersetzt'));
    expect(page()).toHaveAttribute('inert');
  });

  it('Abbrechen wartet auf das Ende und schließt', async () => {
    const { api, end } = await joining();
    await click('Abbrechen');
    expect(api.calls).toEqual(['syncCancelConnect']);
    expect(dialog()).toHaveTextContent('Wird abgebrochen …');
    await end('fail', syncError('cancelled', 'Abgebrochen'));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.getByText('Abgebrochen. Auf diesem Gerät hat sich nichts geändert.')).toBeInTheDocument();
  });

  it('Abbrechen während des Speicherns: Es beginnt gar nicht erst', async () => {
    const { api, connect } = await toJoin();
    let saved: () => void = () => {};
    const off = registerFlusher(() => new Promise<void>((ok) => (saved = ok)));
    fireEvent.click(screen.getByRole('checkbox', { name: 'Verstanden' }));
    await click('Weiter');
    await click('Abbrechen');
    expect(dialog()).toHaveTextContent('Wird abgebrochen …');
    await act(async () => saved());
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(connect).not.toHaveBeenCalled();
    expect(api.calls).toEqual([]);
    expect(screen.getByText('Abgebrochen. Auf diesem Gerät hat sich nichts geändert.')).toBeInTheDocument();
    off();
  });

  it('kommt nach dem Abbrechen doch noch ein Code, wird noch einmal abgebrochen', async () => {
    const { api, put } = await joining();
    await click('Abbrechen');
    await put({ pairing: code() });
    expect(api.calls).toEqual(['syncCancelConnect', 'syncCancelConnect']);
    noButton('Stimmt überein');
  });

  it('lädt die Seite nicht neu, gibt es einen Knopf', async () => {
    const { end, reload } = await joining();
    vi.useFakeTimers();
    await end('done', { joined: true, formerPeers: [], warning: null });
    noButton('Neu laden');
    await act(async () => vi.advanceTimersByTime(6000));
    vi.useRealTimers();
    await click('Neu laden');
    expect(reload).toHaveBeenCalledTimes(2);
  });

  it('scheitert er nach dem Ersetzen, wird trotzdem neu geladen und gesagt, was ist', async () => {
    const { put, end, reload } = await joining();
    await put({ generation: 2 });
    await end('fail', Object.assign(syncError('other', 'Unerwarteter Fehler.'), { stillPaired: 'Mac' }));
    expect(reload).toHaveBeenCalledTimes(1);
    expect(document.body).not.toHaveTextContent('nichts geändert');
    cleanup();
    await app(syncStatus());
    expect(screen.getByText(/hat die Bibliothek von „Mac“ übernommen/)).toHaveTextContent('Danach ging etwas schief: Unerwarteter Fehler.');
  });

  it('ohne Gewissheit heißt es nicht, es habe sich nichts geändert', async () => {
    const { put, end } = await joining();
    await put({ generation: null });
    await end('fail', syncError('unreachable', 'roh'));
    expect(dialog()).not.toHaveTextContent('nichts geändert');
  });

  it('zu spät zum Abbrechen: läuft weiter', async () => {
    const { api, put } = await joining();
    api.syncCancelConnect = async () => Promise.reject(syncError('too_late', 'zu spät'));
    await click('Abbrechen');
    await put({ busy: true, joining: { phase: 'replacing' } });
    expect(dialog()).toHaveTextContent('Das lässt sich nicht mehr abbrechen');
  });
});

describe('Gescheitert: jede Ursache mit nächstem Schritt', () => {
  it('join_error_keeps_the_dialog_with_the_text', async () => {
    const { end, connect } = await joining();
    await end('fail', syncError('pairing_closed', 'roh'));
    expect(screen.getByRole('alert')).toHaveTextContent('Drücke auf „Mac“ zuerst „Gerät hinzufügen“');
    expect(dialog()).toHaveTextContent('Auf diesem Gerät hat sich nichts geändert.');
    expect(screen.getByText('roh').closest('details')).not.toHaveAttribute('open');
    await click('Erneut versuchen');
    expect(connect).toHaveBeenCalledTimes(2);
  });

  it.each([
    ['peer_busy', 'verbindet sich gerade schon'],
    ['busy', 'Warte, bis das fertig ist'],
    ['unreachable', 'antwortet nicht'],
    ['not_found', 'meldet sich nicht mehr im Netz'],
    ['declined', 'Auf „Mac“ wurde abgebrochen'],
    ['pairing_timed_out', 'zwei Minuten'],
    ['backup_unavailable', 'ohne Sicherung ersetzt Weile nichts'],
    ['keychain_unavailable', 'Schlüsselbund'],
    ['peer_removed', '„Neuen Schlüssel erzeugen …“'],
    ['interrupted', 'unterbrochen'],
    ['key_conflict', 'nur der Text'],
  ])('%s', async (kind, text) => {
    const { end } = await joining();
    await end('fail', syncError(kind, 'nur der Text'));
    expect(screen.getByRole('alert')).toHaveTextContent(text);
    expect(button('Erneut versuchen')).toBeInTheDocument();
  });

  it('hilft kein neuer Versuch, gibt es auch keinen Knopf dafür', async () => {
    const { end } = await joining();
    await end('fail', syncError('version_mismatch', 'Bitte Weile auf Mac aktualisieren.'));
    expect(screen.getByRole('alert')).toHaveTextContent('auf Mac aktualisieren');
    noButton('Erneut versuchen');
    cleanup();
    const again = await joining();
    await again.end('fail', syncError('damaged', 'roh'));
    noButton('Erneut versuchen');
    await click('Backups öffnen');
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('das andere Gerät steht hier noch mit altem Schlüssel: hier entfernen', async () => {
    const { end } = await joining({ peers: [peer({ connected: false, lastSeen: NOW - HOUR })] });
    await end('fail', syncError('key_conflict', 'roh'));
    expect(screen.getByRole('alert')).toHaveTextContent('entferne „Mac“ unter „Geräte“');
    noButton('Erneut versuchen');
  });

  it('nach dem Code heißt „nicht erreichbar“ abgerissen, und der eigene Rückzieher ist einer', async () => {
    const { end, put } = await joining();
    await put({ pairing: code() });
    await click('Stimmt überein');
    await put({ pairing: null });
    await end('fail', { ...syncError('unreachable', 'roh'), stillPaired: 'Mac' });
    expect(screen.getByRole('alert')).toHaveTextContent('abgerissen');
    expect(dialog().textContent!.match(/schon in der Liste/g)).toHaveLength(1);
    await click('Erneut versuchen');
    await put({ pairing: code({ code: '111222' }) });
    await click('Nein, abbrechen');
    await put({ pairing: null });
    await end('fail', syncError('declined', 'roh'));
    expect(screen.getByRole('alert')).toHaveTextContent('Du hast den Code abgelehnt');
  });

  const reconnecting = async (status: Partial<SyncStatus> = {}) => {
    const a = await app(syncStatus({ found: [again], documents: 1234, ...status }));
    await click('Mit einem Gerät verbinden …');
    await click(/^Mac/);
    await click('Wieder verbinden');
    return a;
  };

  it('andere Bibliothek beim Wieder verbinden: Beitreten anbieten, mit Warnung', async () => {
    const { end, connect } = await reconnecting();
    await end('fail', syncError('other_library', 'roh'));
    noButton('Erneut versuchen');
    await click('Beitreten …');
    expect(dialog()).toHaveTextContent('1.234 Notizen werden ersetzt.');
    expect(button('Weiter')).toBeDisabled();
    expect(connect).toHaveBeenCalledTimes(1);
  });

  it('dort entfernt: erst fragen, mit den Folgen, dann neuer Schlüssel und noch einmal', async () => {
    const { api, end, connect } = await reconnecting({
      peers: [peer({ connected: false, lastSeen: NOW - HOUR }), peer({ deviceId: 'dev-nas', name: 'NAS', lastSync: NOW })],
    });
    await end('fail', syncError('removed', 'roh'));
    expect(screen.getByRole('alert')).toHaveTextContent('Damit enden auch die Verbindungen dieses Geräts mit NAS.');
    expect(api.calls).toEqual([]);
    await click('Neuen Schlüssel erzeugen und verbinden');
    expect(api.calls).toEqual(['syncNewKey']);
    expect(connect).toHaveBeenCalledTimes(2);
  });
});

describe('Aus einem Notizfenster', () => {
  it('wartet, solange die App gesperrt ist, und öffnet danach', async () => {
    let send: (r: { view: 'doc' | 'person'; id: string; moved?: boolean }) => void = () => {};
    const { api } = await app(syncStatus({ pairing: null }), (x) => (x.onOpenInMain = (h) => ((send = h), () => {})));
    const m = await api.createTopic('Europe/Berlin', 'Garten');
    await act(async () => api.putSync(syncStatus({ pairing: code({ incoming: true }) })));
    act(() => send({ view: 'doc', id: m.id, moved: true }));
    expect(screen.queryByLabelText(`Text ${m.id}`)).toBeNull();
    await act(async () => api.endPairing({ name: 'Mac', result: 'cancelled' }));
    expect(await screen.findByLabelText(`Text ${m.id}`)).toBeInTheDocument();
  });

  /** Eine Notiz wartet, bis der Code verschwindet; dann gilt `after`. */
  const queued = async (after: Partial<SyncStatus>) => {
    let send: (r: { view: 'doc'; id: string; moved: boolean }) => void = () => {};
    const a = await app(syncStatus({ pairing: code({ incoming: true }) }), (x) => (x.onOpenInMain = (h) => ((send = h), () => {})));
    const { id } = await a.api.createTopic('Europe/Berlin', 'Garten');
    act(() => send({ view: 'doc', id, moved: true }));
    await a.put({ pairing: null, ...after });
    return { ...a, text: () => screen.queryByLabelText(`Text ${id}`) };
  };

  it('fällt weg, wenn die Bibliothek inzwischen eine andere ist', async () => {
    const { put, text } = await queued({ generation: 2 });
    await act(async () => {});
    expect(text()).toBeNull();
    await put({ pairing: null, generation: 2 });
    expect(text()).toBeNull();
  });

  it('wartet weiter, solange niemand weiß, welche Bibliothek offen ist', async () => {
    const { put, text } = await queued({ generation: null });
    expect(text()).toBeNull();
    await put({ pairing: null });
    await waitFor(() => expect(text()).toBeInTheDocument());
    cleanup();
    // Auch ohne ein Ereignis: Die App sieht selbst noch einmal nach.
    const again = await queued({ generation: null });
    expect(again.text()).toBeNull();
    again.api.syncStatus = async () => syncStatus();
    await waitFor(() => expect(again.text()).toBeInTheDocument(), { timeout: 3000 });
  });

  it('kann das Hauptfenster nicht, bleibt das Notizfenster offen', async () => {
    const api = createMemoryApi(() => NOW);
    const m = await api.createTopic('Europe/Berlin', 'Garten');
    api.showInMain = async () => Promise.reject(syncError('busy', 'Bitte warten.'));
    const onClose = vi.fn();
    render(<DocWindow api={api} id={m.id} now={() => NOW} onClose={onClose} />);
    await screen.findByLabelText(`Text ${m.id}`);
    await click('Im Hauptfenster öffnen');
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.getByRole('alert')).toHaveTextContent('Im Hauptfenster lässt sich gerade nichts öffnen');
  });
});

describe('Zeichen in der Kopfzeile', () => {
  const badge = () => screen.queryByRole('button', { name: /^Sync:/ });

  it('badge_is_absent_when_sync_is_off', async () => {
    const { put } = await app(syncOff());
    expect(badge()).toBeNull();
    await put({ available: false, enabled: true });
    expect(badge()).toBeNull();
    cleanup();
    await app(null);
    expect(badge()).toBeNull();
  });

  it('nennt den Stand ohne Zeit, öffnet „Sync“ und fragt nicht selbst nach', async () => {
    const { api, put } = await app(syncStatus({ peers: [peer({ lastSync: NOW - 2 * MINUTE })] }));
    const read = vi.spyOn(api, 'syncStatus');
    expect(badge()).toHaveAccessibleName('Sync: Abgeglichen mit Mac');
    await put({ paused: true, running: false });
    expect(badge()).toHaveAccessibleName('Sync: Sync ist pausiert');
    await put({ peers: [peer({ connected: false, problem: 'unreachable', lastSeen: NOW - HOUR })] });
    expect(badge()).toHaveAccessibleName('Sync: Mac nicht erreichbar');
    expect(read).toHaveBeenCalledTimes(2); // je Ereignis einmal, mit der Ansicht zusammen
    fireEvent.click(button('Timeline'));
    await screen.findByText('Noch keine Dokumente.');
    fireEvent.click(badge()!);
    expect(await screen.findByRole('heading', { level: 1, name: 'Sync' })).toBeInTheDocument();
  });

  it('zählt, was auf eine Entscheidung wartet', async () => {
    await app(syncStatus({ peers: [peer({ lastSync: NOW })], openConflicts: 3, openQuestions: 1 }));
    expect(badge()).toHaveAccessibleName('Sync: Abgeglichen mit Mac, 4 Stellen warten auf eine Entscheidung');
    expect(badge()).toHaveTextContent('4');
  });
});

describe('Offene Notiz auf einem anderen Gerät geändert', () => {
  const warning = () => screen.queryAllByText(/^Auf einem anderen Gerät geändert/);
  const changed = async (api: WeileApi & { emit: (e: 'documents-changed') => void }) => {
    await act(async () => api.emit('documents-changed'));
    await act(async () => new Promise((r) => setTimeout(r, 20)));
  };

  async function open(second = false) {
    let ids: string[] = [];
    const a = await app(null, async (api) => {
      for (const title of ['Garten', 'Steuer']) {
        const m = await api.createTopic('Europe/Berlin', title);
        await api.saveDocument(m.id, [para(`${title} alt`)]);
        ids = [...ids, m.id];
      }
    });
    // Unverfälscht vom Editor: Auf einem anderen Gerät geändert heißt hier, an ihm vorbei gespeichert.
    const [api, save] = [a.api, a.api.saveDocument];
    fireEvent.click(button('Themen'));
    fireEvent.click(await screen.findByText('Garten'));
    await screen.findByLabelText(`Text ${ids[0]}`);
    if (second) {
      fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
      fireEvent.change(await screen.findByRole('combobox'), { target: { value: 'Steuer' } });
      fireEvent.keyDown(await screen.findByRole('option', { name: /Steuer/ }), { key: 'Enter', ctrlKey: true });
      fireEvent.keyDown(screen.getByRole('combobox'), { key: 'Enter', ctrlKey: true });
      await screen.findByLabelText(`Text ${ids[1]}`);
    }
    return { ...a, api, ids, save, field: (i = 0) => screen.getByLabelText<HTMLTextAreaElement>(`Text ${ids[i]}`) };
  }

  it('open_note_shows_the_warning, aber nur, wenn sich diese Notiz geändert hat', async () => {
    const { api, ids, save, field } = await open();
    field().focus();
    await changed(api);
    await act(async () => void (await save(ids[1], [para('Steuer neu')])));
    await changed(api);
    expect(warning()).toHaveLength(0);
    await act(async () => void (await save(ids[0], [para('Garten neu')])));
    await changed(api);
    expect(warning()).toHaveLength(1);
    expect(field()).toHaveFocus();
    expect(field()).toHaveValue('Garten alt');
    // Bleibt, auch wenn weitere Ereignisse nichts Neues bringen.
    await changed(api);
    expect(warning()).toHaveLength(1);
    await click('Neu laden');
    expect(field()).toHaveValue('Garten neu');
    expect(warning()).toHaveLength(0);
    await changed(api);
    expect(warning()).toHaveLength(0);
  });

  it('eigenes Speichern ist keine fremde Änderung', async () => {
    const { api, field } = await open();
    fireEvent.change(field(), { target: { value: 'von hier' } });
    fireEvent.change(screen.getByLabelText('Titel'), { target: { value: 'Neuer Titel' } });
    fireEvent.keyDown(window, { key: 's', ctrlKey: true });
    await changed(api);
    expect(warning()).toHaveLength(0);
  });

  it('getippter Text bleibt, und „Neu laden“ gibt es erst wieder ohne ihn', async () => {
    const { api, ids, save, field } = await open();
    await act(async () => void (await save(ids[0], [para('Garten neu')])));
    fireEvent.change(field(), { target: { value: 'mein Satz' } });
    await changed(api);
    expect(warning()).toHaveLength(1);
    expect(field()).toHaveValue('mein Satz');
    noButton('Neu laden');
  });

  it('nur die betroffene Seite der geteilten Ansicht', async () => {
    const { api, ids, save, field } = await open(true);
    await act(async () => void (await save(ids[1], [para('Steuer neu')])));
    await changed(api);
    expect(warning()).toHaveLength(1);
    expect(warning()[0].closest('.wl-docwrap')).toBe(field(1).closest('.wl-docwrap'));
  });

  it('auch im Notizfenster, das von seinem eigenen Speichern erfährt', async () => {
    const api = createMemoryApi(() => NOW);
    const m = await api.createTopic('Europe/Berlin', 'Garten');
    await api.saveDocument(m.id, [para('alt')]);
    render(<DocWindow api={api} id={m.id} now={() => NOW} onClose={() => {}} />);
    const field = await screen.findByLabelText(`Text ${m.id}`);
    fireEvent.change(field, { target: { value: 'von hier' } });
    fireEvent.keyDown(window, { key: 's', ctrlKey: true });
    await changed(api);
    expect(warning()).toHaveLength(0);
    await act(async () => void (await api.saveDocument(m.id, [para('von dort')])));
    await changed(api);
    expect(warning()).toHaveLength(1);
  });

  it('endgültig gelöscht zählt auch', async () => {
    const { api, ids } = await open();
    await act(async () => {
      await api.trash(ids[0]);
      await api.purge(ids[0]);
    });
    await changed(api);
    expect(warning()).toHaveLength(1);
    await click('Neu laden');
    expect(screen.getByText(/endgültig gelöscht/)).toBeInTheDocument();
  });
});

describe('Notizfenster', () => {
  it('sagt, warum sich gerade kein weiteres öffnen lässt', async () => {
    const api = createMemoryApi(() => NOW);
    Object.defineProperty(api, 'windowsSupported', { value: true });
    const m = await api.createDocument('Europe/Berlin', NOW);
    const near = await api.createDocument('Europe/Berlin', NOW + 1);
    await api.setTitle(near.id, 'Daneben');
    await api.saveDocument(near.id, [para('x')]);
    api.openDocWindow = async () => Promise.reject(syncError('busy', 'Bitte warten.'));
    render(<DocWindow api={api} id={m.id} now={() => NOW} onClose={() => {}} />);
    fireEvent.contextMenu(await screen.findByRole('button', { name: /Daneben/ }));
    fireEvent.click(await screen.findByRole('menuitem', { name: /Fenster/ }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Fenster konnte nicht geöffnet werden: Error: Bitte warten.');
  });
});

describe('Bibliothek ersetzt', () => {
  const banner = () => screen.queryByText('Die Bibliothek wurde ersetzt')?.closest('[role=alert]') ?? null;

  it('Text bleibt stehen, Kopieren und Neu laden', async () => {
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } });
    const { api, reload } = await app(null, (x) => x.createTopic('Europe/Berlin', 'Garten'));
    fireEvent.click(button('Themen'));
    fireEvent.click(await screen.findByText('Garten'));
    const field = await screen.findByLabelText(/^Text /);
    api.saveDocument = async () => {
      api.emit('library-replaced');
      throw syncError('library_replaced', 'ersetzt');
    };
    fireEvent.change(field, { target: { value: 'nicht verlieren' } });
    fireEvent.keyDown(window, { key: 's', ctrlKey: true });
    await waitFor(() => expect(banner()).not.toBeNull());
    expect(field).toHaveValue('nicht verlieren');
    expect(banner()).toHaveTextContent('ist nicht gespeichert');
    await click('Text kopieren');
    expect(writeText).toHaveBeenCalledWith('Garten\n\nnicht verlieren');
    expect(banner()).toHaveTextContent('Kopiert.');
    expect(reload).not.toHaveBeenCalled();
    await act(async () => fireEvent.click(within(banner() as HTMLElement).getByRole('button', { name: 'Neu laden' })));
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it('auch nach dem Verlassen der Notiz ist der Text noch da', async () => {
    const { api } = await app(null, (x) => x.createTopic('Europe/Berlin', 'Garten'));
    fireEvent.click(button('Themen'));
    fireEvent.click(await screen.findByText('Garten'));
    fireEvent.change(await screen.findByLabelText(/^Text /), { target: { value: 'fast weg' } });
    api.saveDocument = async () => {
      api.emit('library-replaced');
      throw syncError('library_replaced', 'ersetzt');
    };
    fireEvent.click(button('Aufgaben'));
    await waitFor(() => expect(banner()).toHaveTextContent('Kopiere den Text'));
  });

  it('eine größere Zahl im Zustand reicht, eine unbekannte nicht', async () => {
    const { put } = await app(syncStatus());
    await put({ generation: null });
    expect(banner()).toBeNull();
    await put({ generation: 2 });
    expect(banner()).toHaveTextContent('Lade neu, um weiterzuarbeiten');
    noButton('Text kopieren');
  });

  it('ein eigener Wechsel, der nach dem Ersetzen scheitert, zählt', async () => {
    let fail: (e: unknown) => void = () => {};
    const { put } = await app(syncStatus(), (x) => {
      x.libraryStatus = async () => ({ dir: '/w', isDefault: true, syncService: null, previous: null, defaultHasLibrary: false, host: 'pc' });
      x.moveLibrary = () => new Promise((_, no) => (fail = no));
    });
    await appMenu('Speicherort');
    fireEvent.click(await screen.findByRole('button', { name: 'Verschieben …' }));
    await put({ generation: 2 });
    expect(banner()).toBeNull();
    await act(async () => fail(new Error('Platte voll')));
    expect(banner()).not.toBeNull();
  });

  it('der eigene Beitritt löst sie nicht aus', async () => {
    const { put, end } = await joining();
    await put({ generation: 2 });
    await end('done', { joined: true, formerPeers: [], warning: null });
    await put({ generation: 2, documents: 5 });
    expect(banner()).toBeNull();
  });
});

describe('Wiederherstellen und Wechseln', () => {
  const backups = async (status: SyncStatus | null, other = false) => {
    const api = createMemoryApi(() => NOW);
    api.backupIsOtherLibrary = async () => other;
    api.restoreBackup = async () => {};
    api.putSync(status);
    api.backupStatus = async () => ({
      dir: '/b',
      isDefault: true,
      backups: [{ fileName: 'a.db', createdAt: NOW, size: 1, reason: 'daily' }],
      warnings: [],
      second: null,
    });
    const restored = vi.fn();
    render(<BackupSettings api={api} page onRestored={restored} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Wiederherstellen …' }));
    await act(async () => {});
    return restored;
  };

  it('eine andere Bibliothek: danach geht nur Beitreten; der Name der Sicherung zählt nicht', async () => {
    await backups(syncStatus({ peers: [peer()] }), true);
    expect(screen.getByRole('note')).toHaveTextContent('geht nur Beitreten');
    expect(screen.getByRole('note')).not.toHaveTextContent('Wieder verbinden');
  });

  it('nach dem Wiederherstellen sagt die App einmal, dass Sync aus ist, und führt hin', async () => {
    const restored = await backups(syncStatus({ peers: [peer()] }));
    await click('Ja, wiederherstellen');
    await waitFor(() => expect(restored).toHaveBeenCalled());
    cleanup(); // neu geladen
    const api = createMemoryApi(() => NOW);
    api.putSync(syncOff());
    render(<App api={api} now={() => NOW} reload={() => {}} />);
    const notice = await screen.findByText('Die Sicherung ist wiederhergestellt. Sync ist auf diesem Gerät jetzt aus.');
    await click('Sync öffnen …');
    expect(await screen.findByRole('heading', { level: 1, name: 'Sync' })).toBeInTheDocument();
    expect(notice).not.toBeInTheDocument();
    cleanup();
    render(<App api={api} now={() => NOW} reload={() => {}} />);
    await screen.findByRole('button', { name: 'Themen' });
    expect(screen.queryByText(/Sync ist auf diesem Gerät jetzt aus/)).toBeNull();
  });

  it('war Sync schon aus, gibt es dazu nichts zu sagen', async () => {
    const restored = await backups(syncOff());
    await click('Ja, wiederherstellen');
    await waitFor(() => expect(restored).toHaveBeenCalled());
    expect(sessionStorage.getItem('weile-restored')).toBeNull();
  });

  it('restore_warns_when_synced', async () => {
    await backups(syncStatus({ peers: [peer()] }));
    expect(screen.getByRole('note')).toHaveTextContent('Dieses Gerät verlässt dabei den Verbund. „Wieder verbinden“ holt danach auch das Neuere zurück.');
  });

  it.each([
    ['ohne Kopplung', syncStatus()],
    ['im Browser', null],
  ])('keine Warnung %s', async (_, status) => {
    await backups(status);
    expect(screen.getByRole('button', { name: 'Ja, wiederherstellen' })).toBeInTheDocument();
    expect(screen.queryByRole('note')).toBeNull();
  });

  it('Speicherort: nur eine Bibliothek aus einer Sicherung steht außerhalb des Verbunds', async () => {
    const api = createMemoryApi(() => NOW);
    api.putSync(syncStatus({ peers: [peer()] }));
    api.libraryStatus = async () => ({ dir: '/w', isDefault: true, syncService: null, previous: null, defaultHasLibrary: false, host: 'pc' });
    render(<LibraryView api={api} />);
    expect(await screen.findByRole('note')).toHaveTextContent('Eine Bibliothek aus einer Sicherung gehört zunächst nicht zum Verbund');
    expect(screen.getAllByRole('note')).toHaveLength(1);
  });
});
