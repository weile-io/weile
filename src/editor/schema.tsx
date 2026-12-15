import { t } from '../i18n';
import { BlockNoteSchema, defaultBlockSpecs, defaultInlineContentSpecs } from '@blocknote/core';
import { createReactInlineContentSpec } from '@blocknote/react';
import { useState } from 'react';
import { createPortal } from 'react-dom';
import { DuePicker } from '../components/DuePicker';
import { useMinuteTick } from '../lib/clock';
import { dueStatus, formatDue, localTimeZone, type Due as DueValue } from '../lib/time';
import { FileCardBlock, PdfBlock, TextFileBlock } from './attachments';
import { useDocLinkLabel, docLinkStore, personStore, usePersonLabel } from './docLinkStore';

function DocLinkChip({ id }: { id: string }) {
  const label = useDocLinkLabel(id);
  const missing = label === null;
  return (
    <a
      href="#"
      className={missing ? 'wl-doclink wl-doclink--missing' : 'wl-doclink'}
      title={missing ? t('Dokument existiert nicht mehr') : t('Dokument öffnen')}
      onClick={(e) => {
        e.preventDefault();
        if (!missing) docLinkStore.open(id);
      }}
    >
      @{missing ? t('gelöschtes Dokument') : (label ?? '…')}
    </a>
  );
}

/** Interner Link auf ein anderes Dokument. Gespeichert wird nur die ID. */
export const DocLink = createReactInlineContentSpec(
  { type: 'docLink', propSchema: { documentId: { default: '' } }, content: 'none' },
  { render: ({ inlineContent }) => <DocLinkChip id={inlineContent.props.documentId} /> },
);

function PersonChip({ id }: { id: string }) {
  const label = usePersonLabel(id);
  const missing = label === null;
  return (
    <a
      href="#"
      className={missing ? 'wl-person wl-person--missing' : 'wl-person'}
      title={missing ? t('Person existiert nicht mehr') : t('Person öffnen')}
      onClick={(e) => {
        e.preventDefault();
        if (!missing) personStore.open(id);
      }}
    >
      @{missing ? t('gelöschte Person') : (label ?? '…')}
    </a>
  );
}

/** Erwähnung einer Person. Gespeichert wird nur die ID; angezeigt der aktuelle Name. */
export const PersonMention = createReactInlineContentSpec(
  { type: 'personMention', propSchema: { personId: { default: '' } }, content: 'none' },
  { render: ({ inlineContent }) => <PersonChip id={inlineContent.props.personId} /> },
);

/** Tag im Text, z. B. #verein. */
export const Tag = createReactInlineContentSpec(
  { type: 'tag', propSchema: { name: { default: '' } }, content: 'none' },
  { render: ({ inlineContent }) => <span className="wl-tag">#{inlineContent.props.name}</span> },
);

/** Position eines Popovers unter einem Element bzw. Bereich (Fensterkoordinaten). */
export function popoverPosition(rect: { left: number; bottom: number }): React.CSSProperties {
  return { position: 'fixed', left: Math.max(8, Math.min(rect.left, window.innerWidth - 420)), top: rect.bottom + 6, zIndex: 1000 };
}

function DueChip({ due, editable, onChange }: { due: DueValue; editable: boolean; onChange: (d: DueValue) => void }) {
  const [anchor, setAnchor] = useState<DOMRect | null>(null);
  useMinuteTick(); // überfällig/heute auch nach Mitternacht richtig
  const status = dueStatus(due, Date.now());
  return (
    <>
      <button
        type="button"
        className={`wl-due wl-due--${status}`}
        title={editable ? t('Fälligkeit ändern (zum Entfernen löschen)') : t('Fällig')}
        disabled={!editable}
        onClick={(e) => setAnchor(e.currentTarget.getBoundingClientRect())}
      >
        📅 {formatDue(due, Date.now())}
      </button>
      {anchor &&
        createPortal(
          <div style={popoverPosition(anchor)}>
            <DuePicker
              value={due}
              now={Date.now}
              onApply={(d) => {
                setAnchor(null);
                onChange(d);
              }}
              onCancel={() => setAnchor(null)}
            />
          </div>,
          document.body,
        )}
    </>
  );
}

/**
 * Fälligkeit einer Aufgabe, z. B. „📅 morgen“. `at` in ms UTC (ganztägig: Beginn des lokalen Tags),
 * `tz` = Zone, in der sie gemeint ist. Rust leitet daraus `tasks.due_at` ab.
 */
export const Due = createReactInlineContentSpec(
  { type: 'due', propSchema: { at: { default: 0 }, allDay: { default: true }, tz: { default: '' } }, content: 'none' },
  {
    render: ({ inlineContent, updateInlineContent, editor }) => (
      <DueChip
        due={{ at: inlineContent.props.at, allDay: inlineContent.props.allDay }}
        editable={editor.isEditable}
        onChange={(d) => updateInlineContent({ type: 'due', props: { at: d.at, allDay: d.allDay, tz: localTimeZone() } })}
      />
    ),
  },
);

export const schema = BlockNoteSchema.create({
  // Anhänge (F23): Bild, Video, Audio wie BlockNote; PDF und Text mit Vorschau; der Rest als Karte.
  // Beim Reinziehen gewinnt der letzte Block, dessen `fileBlockAccept` passt – daher PDF/Text am Ende.
  blockSpecs: { ...defaultBlockSpecs, file: FileCardBlock(), pdf: PdfBlock(), textFile: TextFileBlock() },
  inlineContentSpecs: { ...defaultInlineContentSpecs, docLink: DocLink, tag: Tag, due: Due, personMention: PersonMention },
});
