import { defaultBlockSpecs, type BlockNoteEditor } from '@blocknote/core';
import { createReactBlockSpec } from '@blocknote/react';
import { useEffect, useState } from 'react';
import { flushSync } from 'react-dom';
import type { AttachmentState } from '../api/types';
import { t } from '../i18n';
import { attachmentHost, hashOf, TEXT_EXT } from '../lib/attachments';
import { followAttachment, missingRoom, missingText, sourceOf, useAttachment } from '../lib/attachmentState';
import { holdScroll } from './adopt';

export { ATTACHMENT_PREFIX, attachmentBlock, fileKind, hasFiles, hashOf, type FileKind } from '../lib/attachments';

// eslint-disable-next-line @typescript-eslint/no-explicit-any
type AnyEditor = BlockNoteEditor<any, any, any>;

const fileProps = {
  name: { default: '' },
  url: { default: '' },
  caption: { default: '' },
} as const;

/** Wie `holdScroll`; steht der Cursor zu sehen in einem Block, bleibt dieser an seiner Stelle. */
function hold(editor: AnyEditor, change: () => void) {
  const writing = editor.isFocused() ? editor.getTextCursorPosition().block.id : undefined;
  holdScroll(editor.domElement, change, writing);
}

function OpenButton({ url, disabled = false }: { url: string; disabled?: boolean }) {
  const [failure, setFailure] = useState<string | null>(null);
  const hash = hashOf(url);
  if (!hash) return null;
  return (
    <>
      <button
        type="button"
        className="wl-btn wl-btn--small"
        contentEditable={false}
        disabled={disabled}
        onClick={() => attachmentHost.open(hash).then(() => setFailure(null), (e) => setFailure(String(e)))}
      >
        {t('Öffnen')}
      </button>
      {failure && !disabled && <span className="wl-hint wl-hint--error">{failure}</span>}
    </>
  );
}

const Missing = ({ state }: { state: AttachmentState | null }) => 
  state && (
    <p className="wl-hint wl-file__missing" {...missingRoom(state)}>
      <span>{missingText(state)}</span>
    </p>
  );

function Pending({ name }: { name: string }) {
  return <div className="wl-file wl-file--pending">{name ? t('„{name}“ wird gespeichert …', { name }) : t('Datei wird gespeichert …')}</div>;
}

function FileHead({ icon, name, url, missing }: { icon: string; name: string; url: string; missing: AttachmentState | null }) {
  return (
    <div className="wl-file__head">
      <span aria-hidden="true">{icon}</span>
      <span className="wl-file__name">{name || t('Datei')}</span>
      <OpenButton url={url} disabled={missing !== null} />
    </div>
  );
}

interface FileProps {
  url: string;
  name: string;
  editor: AnyEditor;
}

function Pdf({ url, name }: FileProps) {
  // Der eingebetteten Ansicht ist nicht anzumerken, ob etwas fehlt. Der Platz bleibt gleich groß.
  const { missing, known, attempt, src } = useAttachment(url, { probe: true });
  return (
    <div className="wl-file wl-file--pdf" contentEditable={false}>
      <FileHead icon="📄" name={name} url={url} missing={missing} />
      {missing ? (
        <div className="wl-file__pdf wl-file__pdf--missing">
          <Missing state={missing} />
        </div>
      ) : (
        <iframe key={attempt} className="wl-file__pdf" src={known ? src : undefined} title={name || 'PDF'} />
      )}
    </div>
  );
}

/** PDF: eingebettete Ansicht des Systems, darüber Name und „Öffnen“. */
export const PdfBlock = createReactBlockSpec(
  { type: 'pdf', propSchema: fileProps, content: 'none' },
  {
    meta: { fileBlockAccept: ['application/pdf', '.pdf'] },
    render: ({ block, editor }) => {
      const { url, name } = block.props;
      return url ? <Pdf key={url} url={url} name={name} editor={editor as unknown as AnyEditor} /> : <Pending name={name} />;
    },
  },
);

const PREVIEW_BYTES = 20_000;
const PREVIEW_LINES = 200;

function TextFile({ url, name, editor }: FileProps) {
  const { missing, attempt, src, failed, loaded } = useAttachment(url, { change: (f) => hold(editor, f) });
  const [text, setText] = useState<string | null>(null);
  const [unreadable, setUnreadable] = useState(false);
  useEffect(() => {
    let alive = true;
    fetch(src, { headers: { Range: `bytes=0-${PREVIEW_BYTES - 1}` } })
      .then((r) => (r.ok ? r.text() : Promise.reject(new Error(String(r.status)))))
      .then(
        (t) => {
          if (!alive) return;
          const show = () => {
            setText(t);
            loaded();
          };
          if (attempt) hold(editor, () => flushSync(show));
          else show();
        },
        () => {
          if (!alive) return;
          setUnreadable(true);
          failed();
        },
      );
    return () => {
      alive = false;
    };
  }, [src]);
  const lines = text?.split('\n') ?? [];
  const cut = lines.length > PREVIEW_LINES || (text?.length ?? 0) >= PREVIEW_BYTES;
  return (
    <div className="wl-file wl-file--text" contentEditable={false}>
      <FileHead icon="📝" name={name} url={url} missing={missing} />
      {text !== null ? (
        <>
          <pre className="wl-file__text">{lines.slice(0, PREVIEW_LINES).join('\n')}</pre>
          {cut && <p className="wl-hint">{t('Gekürzt – vollständig mit „Öffnen“.')}</p>}
        </>
      ) : missing ? (
        <Missing state={missing} />
      ) : (
        <p className="wl-hint">{unreadable ? t('Vorschau nicht verfügbar.') : t('Lade Vorschau …')}</p>
      )}
    </div>
  );
}

/** Text und Quelltext: Anfang der Datei als Vorschau. */
export const TextFileBlock = createReactBlockSpec(
  { type: 'textFile', propSchema: fileProps, content: 'none' },
  {
    meta: {
      fileBlockAccept: ['text/*', 'application/json', 'application/xml', ...[...TEXT_EXT].map((e) => `.${e}`)],
    },
    render: ({ block, editor }) => {
      const { url, name } = block.props;
      return url ? <TextFile key={url} url={url} name={name} editor={editor as unknown as AnyEditor} /> : <Pending name={name} />;
    },
  },
);

function FileCard({ url, name, editor }: FileProps) {
  const { missing } = useAttachment(url, { probe: true, change: (f) => hold(editor, f) });
  return (
    <div className="wl-file wl-file--card" contentEditable={false}>
      <FileHead icon="📎" name={name} url={url} missing={missing} />
      <Missing state={missing} />
    </div>
  );
}

/** Alles andere: Dateikarte mit Name, Klick öffnet im zugehörigen Programm. Ersetzt BlockNotes `file`. */
export const FileCardBlock = createReactBlockSpec(
  { type: 'file', propSchema: fileProps, content: 'none' },
  {
    meta: { fileBlockAccept: ['*/*'] },
    render: ({ block, editor }) => {
      const { url, name } = block.props;
      return url ? <FileCard key={url} url={url} name={name} editor={editor as unknown as AnyEditor} /> : <Pending name={name} />;
    },
  },
);

const ICONS = { image: '🖼', video: '🎞', audio: '🔊' };

/** Bild, Video und Audio zeigt BlockNote selbst; fehlt die Datei, steht statt des Bilds eine Karte da. */
function watchMedia(kind: keyof typeof ICONS, { url, name }: { url: string; name: string }, dom: HTMLElement, editor: AnyEditor): () => void {
  const hash = hashOf(url);
  if (!hash) return () => {};
  const box = dom.querySelector('.bn-file-block-content-wrapper') ?? dom;
  const media = dom.querySelector<HTMLImageElement | HTMLMediaElement>('img, video, audio');
  const card = document.createElement('div');
  card.className = 'wl-file wl-file--card';
  card.contentEditable = 'false';
  const [head, icon, title, hint, text] = ['div', 'span', 'span', 'p', 'span'].map((tag) => document.createElement(tag));
  head.className = 'wl-file__head';
  icon.ariaHidden = 'true';
  icon.textContent = ICONS[kind];
  title.className = 'wl-file__name';
  title.textContent = name || t('Datei');
  hint.className = 'wl-hint wl-file__missing';
  hint.append(text);
  head.append(icon, title);
  card.append(...(media ? [head] : []), hint); // ohne Vorschau steht der Name schon da

  let attempt = 0;
  let missing: AttachmentState | null = null;
  const follower = followAttachment(hash, (next) => {
    if (next.missing !== missing)
      hold(editor, () => {
        if (next.missing) {
          text.textContent = missingText(next.missing);
          for (const [k, v] of Object.entries(missingRoom(next.missing))) hint.setAttribute(k, v);
        }
        box.classList.toggle('wl-media--missing', !!next.missing && !!media);
        if (!next.missing) card.remove();
        else if (!card.isConnected) box.prepend(card);
      });
    missing = next.missing;
    if (media && next.attempt !== attempt) media.src = sourceOf(url, next.attempt);
    attempt = next.attempt;
  });
  // Beim Kopieren baut BlockNote den Block auch außerhalb der Seite auf; dort räumt ihn niemand weg.
  const shown = (f: () => void) => () => void (dom.isConnected && f());
  media?.addEventListener('error', shown(follower.failed));
  media?.addEventListener(kind === 'image' ? 'load' : 'loadedmetadata', follower.loaded);
  const probe = media ? undefined : setTimeout(shown(follower.check));
  return () => {
    clearTimeout(probe);
    follower.stop();
  };
}

// eslint-disable-next-line @typescript-eslint/no-explicit-any
function watched<S extends { implementation: { render?: (...args: any[]) => any } }>(kind: keyof typeof ICONS, spec: S): S {
  const render = spec.implementation.render!;
  return {
    ...spec,
    implementation: {
      ...spec.implementation,
      render(this: unknown, block: { props: { url: string; name: string } }, editor: AnyEditor) {
        const out = render.call(this, block, editor);
        const stop = watchMedia(kind, block.props, out.dom, editor);
        return {
          ...out,
          destroy: () => {
            stop();
            out.destroy?.();
          },
        };
      },
    },
  };
}

export const mediaBlocks = {
  image: watched('image', defaultBlockSpecs.image),
  video: watched('video', defaultBlockSpecs.video),
  audio: watched('audio', defaultBlockSpecs.audio),
};
