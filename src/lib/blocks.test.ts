import { describe, expect, it } from 'vitest';
import { extractBlocks, joinInline } from './blocks';

describe('joinInline', () => {
  it('setzt vor Satzzeichen und nach öffnenden Klammern kein Leerzeichen', () => {
    expect(joinInline(['Mit ', '@Sepp Huber', ': Termin mit ', 'Anna', ', danach (', '#verein', ').'])).toBe(
      'Mit @Sepp Huber: Termin mit Anna, danach (#verein).',
    );
  });

  it('trennt Stücke ohne Leerzeichen und fasst mehrfache zusammen', () => {
    expect(joinInline(['Zelle', 'Zwei', '', '  drei  '])).toBe('Zelle Zwei drei');
  });
});

describe('extractBlocks', () => {
  it('schreibt Erwähnungen ohne Leerzeichen vor dem folgenden Satzzeichen', () => {
    const ex = extractBlocks(
      [
        {
          id: '1',
          type: 'paragraph',
          props: {},
          content: [
            { type: 'text', text: 'Mit ', styles: {} },
            { type: 'personMention', props: { personId: 'p1' } },
            { type: 'text', text: '.', styles: {} },
          ],
          children: [],
        },
      ],
      () => 'Anna Berger',
    );
    expect(ex.text).toBe('Mit @Anna Berger.');
  });
});
