import { t } from '../i18n';
import { BlockNoteSchema, defaultBlockSpecs, defaultInlineContentSpecs } from '@blocknote/core';
import { createReactInlineContentSpec } from '@blocknote/react';
import { useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { DuePicker } from '../components/DuePicker';
import { Menu } from '../components/Menu';
import type { TaskStatus } from '../api/types';
import { replaceStatus, statusChipOf, statusParts, TASK_TYPE, type StatusChip } from '../lib/blocks';
import { statusLabel, TASK_STATUSES } from '../lib/taskStatus';
import { useMinuteTick } from '../lib/clock';
import { dueStatus, formatDue, localTimeZone, type Due as DueValue } from '../lib/time';
import { FileCardBlock, mediaBlocks, PdfBlock, TextFileBlock } from './attachments';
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

type AnyEditor = {
  isEditable: boolean;
  getBlock: (id: string) => { id: string; type: string; props: Record<string, unknown>; content?: unknown } | undefined;
  updateBlock: (id: string, update: Record<string, unknown>) => unknown;
};

/** Setzt die Phase der Aufgabe, in deren Block `el` steht: Haken und Chip in einem Schritt. */
export function applyStatus(editor: AnyEditor, el: Element, status: TaskStatus) {
  const id = el.closest('[data-node-type="blockOuter"]')?.getAttribute('data-id');
  const block = id ? editor.getBlock(id) : undefined;
  if (!block) return;
  const { checked, chip } = statusParts(status);
  if (block.type === TASK_TYPE) editor.updateBlock(block.id, { props: { checked }, content: replaceStatus(block.content, chip) });
  else editor.updateBlock(block.id, { content: replaceStatus(block.content, chip) });
}

function StatusChipView({ value, editor }: { value: string; editor: AnyEditor }) {
  const chip = (statusChipOf([{ type: 'status', props: { value } }]) ?? 'inProgress') as StatusChip;
  const label = statusLabel(chip);
  const ref = useRef<HTMLSpanElement>(null);
  if (!editor.isEditable) return <span className={`wl-status wl-status--${chip}`}>{label}</span>;
  return (
    <span ref={ref} className="wl-status-wrap">
      <Menu
        label={t('Status: {status} – ändern', { status: label })}
        className={`wl-status wl-status--${chip}`}
        items={[
          ...TASK_STATUSES.map((s) => ({ label: statusLabel(s), run: () => ref.current && applyStatus(editor, ref.current, s) })),
          { label: t('Status entfernen'), run: () => ref.current && applyStatus(editor, ref.current, 'open') },
        ]}
      >
        {label}
      </Menu>
    </span>
  );
}

/**
 * Phase einer Aufgabe für das Board, z. B. „In Arbeit“. Zusammen mit dem Haken des Checklisten-Blocks
 * ergibt sie die Phase (Rust: `blocks::task_status`); ein Chip, der nicht zum Haken passt, erscheint blass.
 */
export const Status = createReactInlineContentSpec(
  { type: 'status', propSchema: { value: { default: 'inProgress' } }, content: 'none' },
  { render: ({ inlineContent, editor }) => <StatusChipView value={inlineContent.props.value} editor={editor as unknown as AnyEditor} /> },
);

/** Ziel für Popover des Editors: in der App, damit sie gesperrt sind, wenn sie es ist. */
export const popoverRoot = () => document.querySelector('.wl-app') ?? document.body;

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
          popoverRoot(),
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
  blockSpecs: { ...defaultBlockSpecs, ...mediaBlocks, file: FileCardBlock(), pdf: PdfBlock(), textFile: TextFileBlock() },
  inlineContentSpecs: { ...defaultInlineContentSpecs, docLink: DocLink, tag: Tag, due: Due,
    status: Status, personMention: PersonMention },
});
