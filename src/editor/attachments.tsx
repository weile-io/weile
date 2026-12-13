import { createReactBlockSpec } from '@blocknote/react';
import { useEffect, useState } from 'react';
import { attachmentHost, hashOf, TEXT_EXT } from '../lib/attachments';

export { ATTACHMENT_PREFIX, attachmentBlock, fileKind, hasFiles, hashOf, type FileKind } from '../lib/attachments';


const fileProps = {
  name: { default: '' },
  url: { default: '' },
  caption: { default: '' },
} as const;

function OpenButton({ url, label = 'Öffnen' }: { url: string; label?: string }) {
  const [failure, setFailure] = useState<string | null>(null);
  const hash = hashOf(url);
  if (!hash) return null;
  return (
    <>
      <button
        type="button"
        className="ctx-btn ctx-btn--small"
        contentEditable={false}
        onClick={() => attachmentHost.open(hash).then(() => setFailure(null), (e) => setFailure(String(e)))}
      >
        {label}
      </button>
      {failure && <span className="ctx-hint ctx-hint--error">{failure}</span>}
    </>
  );
}

function Pending({ name }: { name: string }) {
  return <div className="ctx-file ctx-file--pending">{name ? `„${name}“ wird gespeichert …` : 'Datei wird gespeichert …'}</div>;
}

function FileHead({ icon, name, url }: { icon: string; name: string; url: string }) {
  return (
    <div className="ctx-file__head">
      <span aria-hidden="true">{icon}</span>
      <span className="ctx-file__name">{name || 'Datei'}</span>
      <OpenButton url={url} />
    </div>
  );
}

/** PDF: eingebettete Ansicht des Systems, darüber Name und „Öffnen“. */
export const PdfBlock = createReactBlockSpec(
  { type: 'pdf', propSchema: fileProps, content: 'none' },
  {
    meta: { fileBlockAccept: ['application/pdf', '.pdf'] },
    render: ({ block }) => {
      const { url, name } = block.props;
      if (!url) return <Pending name={name} />;
      return (
        <div className="ctx-file ctx-file--pdf" contentEditable={false}>
          <FileHead icon="📄" name={name} url={url} />
          <iframe className="ctx-file__pdf" src={attachmentHost.url(url)} title={name || 'PDF'} />
        </div>
      );
    },
  },
);

const PREVIEW_BYTES = 20_000;
const PREVIEW_LINES = 200;

function TextPreview({ url }: { url: string }) {
  const [text, setText] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let alive = true;
    fetch(attachmentHost.url(url), { headers: { Range: `bytes=0-${PREVIEW_BYTES - 1}` } })
      .then((r) => (r.ok ? r.text() : Promise.reject(new Error(String(r.status)))))
      .then((t) => alive && setText(t), () => alive && setFailed(true));
    return () => {
      alive = false;
    };
  }, [url]);
  if (failed) return <p className="ctx-hint">Vorschau nicht verfügbar.</p>;
  if (text === null) return <p className="ctx-hint">Lade Vorschau …</p>;
  const lines = text.split('\n');
  const cut = lines.length > PREVIEW_LINES || text.length >= PREVIEW_BYTES;
  return (
    <>
      <pre className="ctx-file__text">{lines.slice(0, PREVIEW_LINES).join('\n')}</pre>
      {cut && <p className="ctx-hint">Gekürzt – vollständig mit „Öffnen“.</p>}
    </>
  );
}

/** Text und Quelltext: Anfang der Datei als Vorschau. */
export const TextFileBlock = createReactBlockSpec(
  { type: 'textFile', propSchema: fileProps, content: 'none' },
  {
    meta: {
      fileBlockAccept: ['text/*', 'application/json', 'application/xml', ...[...TEXT_EXT].map((e) => `.${e}`)],
    },
    render: ({ block }) => {
      const { url, name } = block.props;
      if (!url) return <Pending name={name} />;
      return (
        <div className="ctx-file ctx-file--text" contentEditable={false}>
          <FileHead icon="📝" name={name} url={url} />
          <TextPreview url={url} />
        </div>
      );
    },
  },
);

/** Alles andere: Dateikarte mit Name, Klick öffnet im zugehörigen Programm. Ersetzt BlockNotes `file`. */
export const FileCardBlock = createReactBlockSpec(
  { type: 'file', propSchema: fileProps, content: 'none' },
  {
    meta: { fileBlockAccept: ['*/*'] },
    render: ({ block }) => {
      const { url, name } = block.props;
      if (!url) return <Pending name={name} />;
      return (
        <div className="ctx-file ctx-file--card" contentEditable={false}>
          <FileHead icon="📎" name={name} url={url} />
        </div>
      );
    },
  },
);
