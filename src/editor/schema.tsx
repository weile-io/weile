import { BlockNoteSchema, defaultInlineContentSpecs } from '@blocknote/core';
import { createReactInlineContentSpec } from '@blocknote/react';
import { useDocLinkLabel, docLinkStore, personStore, usePersonLabel } from './docLinkStore';

function DocLinkChip({ id }: { id: string }) {
  const label = useDocLinkLabel(id);
  const missing = label === null;
  return (
    <a
      href="#"
      className={missing ? 'ctx-doclink ctx-doclink--missing' : 'ctx-doclink'}
      title={missing ? 'Dokument existiert nicht mehr' : 'Dokument öffnen'}
      onClick={(e) => {
        e.preventDefault();
        if (!missing) docLinkStore.open(id);
      }}
    >
      @{missing ? 'gelöschtes Dokument' : (label ?? '…')}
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
      className={missing ? 'ctx-person ctx-person--missing' : 'ctx-person'}
      title={missing ? 'Person existiert nicht mehr' : 'Person öffnen'}
      onClick={(e) => {
        e.preventDefault();
        if (!missing) personStore.open(id);
      }}
    >
      @{missing ? 'gelöschte Person' : (label ?? '…')}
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
  { render: ({ inlineContent }) => <span className="ctx-tag">#{inlineContent.props.name}</span> },
);

export const schema = BlockNoteSchema.create({
  inlineContentSpecs: { ...defaultInlineContentSpecs, docLink: DocLink, tag: Tag, personMention: PersonMention },
});
