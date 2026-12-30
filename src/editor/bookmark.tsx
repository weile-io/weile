import type { BlockNoteEditor } from '@blocknote/core';
import { createReactBlockSpec } from '@blocknote/react';
import { useState } from 'react';
import { createPortal } from 'react-dom';
import type { BlockJson, LinkEdit } from '../api/types';
import { LinkBadge, LinkForm } from '../components/LinkForm';
import { Menu } from '../components/Menu';
import { t } from '../i18n';
import { BOOKMARK_TYPE, linkChange, linkProps } from '../lib/blocks';
import { bookmarkBlock, bookmarkInline, enterInfo, found, linkHost, lookUp, siteOf, useLookup, webUrl } from '../lib/webLinks';
import { editBlock } from './adopt';
import { popoverPosition, popoverRoot } from './popover';

// eslint-disable-next-line @typescript-eslint/no-explicit-any
type AnyEditor = BlockNoteEditor<any, any, any>;

/** Welche Editoren gerade offen sind, und zu welchem Dokument. */
const homes = new WeakMap<object, string>();
export function linkHome(editor: AnyEditor, documentId: string): () => void {
  homes.set(editor, documentId);
  return () => void homes.delete(editor);
}

const linkOf = (editor: AnyEditor, id: string) => {
  const block = editor.getBlock(id) as unknown as BlockJson | undefined;
  return block?.type === BOOKMARK_TYPE ? block : undefined;
};

function change(editor: AnyEditor, id: string, link: LinkEdit) {
  const block = linkOf(editor, id);
  const props = linkChange(link);
  if (block && Object.keys(props).length) editBlock(editor, { ...block, props: { ...block.props, ...props } });
}

/** Holt Titel und Beschreibung für eine Karte. Ist die Notiz inzwischen zu, landen sie über die Schnittstelle darin. */
export async function fillCard(editor: AnyEditor, id: string, overwrite = false): Promise<void> {
  const api = linkHost.api;
  const block = linkOf(editor, id);
  const documentId = homes.get(editor);
  if (!api || !block || !documentId) return;
  const info = await lookUp(api, id, linkProps(block.props).url);
  if (!info) return;
  const open = homes.has(editor);
  if (!open) return enterInfo(api, { documentId, blockId: id }, info, overwrite);
  const now = linkOf(editor, id);
  if (!now) return;
  const { title, description } = linkProps(now.props);
  if (overwrite || !(title || description)) change(editor, id, found(info));
}

/** Eine einzelne Adresse in einem leeren Absatz wird zur Karte; der Cursor steht danach in einem Absatz darunter. */
export function pasteLink(editor: AnyEditor, text: string): boolean {
  const url = webUrl(text);
  if (!url) return false;
  const { block, nextBlock } = editor.getTextCursorPosition();
  if (block.type !== 'paragraph' || !Array.isArray(block.content) || block.content.length || block.children.length) return false;
  const card = bookmarkBlock(url);
  const empty = nextBlock?.type === 'paragraph' && Array.isArray(nextBlock.content) && !nextBlock.content.length;
  editor.transact(() => {
    const { insertedBlocks } = editor.replaceBlocks([block], [card, ...(empty ? [] : [{ type: 'paragraph' }])] as never);
    editor.setTextCursorPosition(empty ? nextBlock : insertedBlocks[1], 'start');
  });
  void fillCard(editor, card.id).catch((e) => console.error('Link:', e));
  return true;
}

function LinkCard({ id, props, editor }: { id: string; props: Record<string, unknown>; editor: AnyEditor }) {
  const { url, title, description, tags } = linkProps(props);
  const lookup = useLookup(id);
  const [anchor, setAnchor] = useState<{ left: number; bottom: number } | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const attempt = (p: Promise<unknown> | undefined) => void p?.then(() => setFailure(null), (e) => setFailure(String(e)));
  const open = () => attempt(linkHost.api?.openLink(url));
  const edit = () => {
    const el = editor.domElement?.querySelector(`.bn-block[data-id="${CSS.escape(id)}"] .wl-link`);
    const r = el?.getBoundingClientRect();
    // Passt das Fenster darunter nicht mehr hin, liegt es über der Karte.
    if (r) setAnchor({ left: r.left, bottom: Math.max(8, Math.min(r.bottom, window.innerHeight - 450)) });
  };
  const fetchAgain = () => attempt(fillCard(editor, id, true));
  const name = title || siteOf(url);
  return (
    <div className="wl-link wl-link--card" contentEditable={false}>
      <LinkBadge title={title} />
      <div className="wl-link__main">
        <button type="button" className="wl-link__title" title={url} onClick={open}>
          {name}
        </button>
        {description && <span className="wl-link__about">{description}</span>}
        <span className="wl-link__meta">
          {title && <span>{siteOf(url)}</span>}
          {tags.map((tag) => (
            <span key={tag} className="wl-tag">
              #{tag}
            </span>
          ))}
          {lookup?.loading ? (
            <span role="status">{t('wird abgerufen …')}</span>
          ) : (
            !title && editor.isEditable && (
              <span title={lookup?.why}>
                {lookup && `${t('Titel nicht abrufbar')}, `}
                <button type="button" className="wl-link__inline" onClick={edit}>
                  {t('selbst eintragen')}
                </button>
              </span>
            )
          )}
        </span>
        {failure && <span className="wl-hint wl-hint--error">{failure}</span>}
      </div>
      <div className="wl-link__actions">
        <button type="button" className="wl-btn wl-btn--quiet wl-btn--small" aria-label={t('„{name}“ im Browser öffnen', { name })} onClick={open}>
          ↗
        </button>
        {editor.isEditable && (
          <Menu
            label={t('Weitere Aktionen für „{name}“', { name })}
            className="wl-btn wl-btn--quiet wl-btn--small"
            items={[
              { label: t('Bearbeiten'), run: edit },
              { label: t('Neu abrufen'), run: fetchAgain },
              { label: t('Adresse kopieren'), run: () => attempt(navigator.clipboard.writeText(url)) },
              { label: t('In Text umwandeln'), run: () => void editor.updateBlock(id, { type: 'paragraph', content: bookmarkInline(props) } as never) },
            ]}
          />
        )}
      </div>
      {anchor &&
        createPortal(
          <div className="wl-popover wl-popover--link" style={popoverPosition(anchor)}>
            <LinkForm
              blockId={id}
              url={url}
              value={{ title, description, tags }}
              onSave={(typed) => {
                setAnchor(null);
                change(editor, id, typed);
              }}
              onCancel={() => setAnchor(null)}
              onFetch={fetchAgain}
            />
          </div>,
          popoverRoot(),
        )}
    </div>
  );
}

/** Gespeicherter Link als Karte. Titel und Beschreibung stehen im Block; der Reiter „Links“ sammelt sie. */
export const BookmarkBlock = createReactBlockSpec(
  { type: BOOKMARK_TYPE, propSchema: { url: { default: '' }, title: { default: '' }, description: { default: '' }, tags: { default: '' } }, content: 'none' },
  {
    render: ({ block, editor }) => <LinkCard id={block.id} props={block.props} editor={editor as unknown as AnyEditor} />,
    // Zum Kopieren in andere Programme.
    toExternalHTML: ({ block }) => {
      const { url, title, description, tags } = linkProps(block.props);
      return (
        <p>
          {webUrl(url) ? <a href={url}>{title || url}</a> : title || url}
          {description && ` – ${description}`}
          {tags.map((tag) => ` #${tag}`).join('')}
        </p>
      );
    },
  },
);
