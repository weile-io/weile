import { quickTaskBlocks, splitDue, taskContent } from './quickTask';

describe('Aufgabe ohne Notiz', () => {
  it('macht #tags zu Tags und lässt den Rest Text', () => {
    expect(taskContent('Milch kaufen #Einkauf und #bio-laden')).toEqual([
      { type: 'text', text: 'Milch kaufen ', styles: {} },
      { type: 'tag', props: { name: 'einkauf' } },
      { type: 'text', text: ' und ', styles: {} },
      { type: 'tag', props: { name: 'bio-laden' } },
    ]);
    expect(taskContent('#a')).toEqual([{ type: 'tag', props: { name: 'a' } }]);
    // Kein Tag mitten im Wort und kein leeres `#`.
    expect(taskContent('C# und Raum#2 und # x')).toEqual([{ type: 'text', text: 'C# und Raum#2 und # x', styles: {} }]);
  });

  it('ist ein offener Checklisten-Block', () => {
    const [b] = quickTaskBlocks('  Anrufen  ');
    expect(b.type).toBe('checkListItem');
    expect(b.props).toMatchObject({ checked: false });
    expect(b.content).toEqual([{ type: 'text', text: 'Anrufen', styles: {} }]);
  });

  it('legt eine Fälligkeit als Inline-Element an', () => {
    const [b] = quickTaskBlocks('Anrufen', { at: 5, allDay: true, tz: 'Europe/Berlin' });
    expect(b.content).toEqual([
      { type: 'text', text: 'Anrufen', styles: {} },
      { type: 'text', text: ' ', styles: {} },
      { type: 'due', props: { at: 5, allDay: true, tz: 'Europe/Berlin' } },
    ]);
  });
});

describe('Fälligkeit im Text', () => {
  const now = new Date(2026, 11, 19, 12).getTime(); // Samstag
  const day = (d: number, h = 0) => new Date(2026, 11, d, h).getTime();

  it('erkennt Zeitangaben am Ende und nimmt Füllwörter mit', () => {
    expect(splitDue('Anrufen morgen 10 Uhr', now)).toEqual({
      text: 'Anrufen',
      due: { at: day(20, 10), allDay: false },
      matched: 'morgen 10 Uhr',
    });
    expect(splitDue('Steuer abgeben bis Fr', now)).toMatchObject({ text: 'Steuer abgeben', due: { at: day(25), allDay: true }, matched: 'bis Fr' });
    expect(splitDue('Call Anna by tomorrow', now)).toMatchObject({ text: 'Call Anna', matched: 'by tomorrow' });
  });

  it('lässt Tags am Ende stehen', () => {
    expect(splitDue('Milch kaufen morgen #einkauf', now)).toMatchObject({ text: 'Milch kaufen #einkauf', matched: 'morgen' });
  });

  it('lässt normalen Text in Ruhe', () => {
    expect(splitDue('Milch kaufen', now)).toBeNull();
    expect(splitDue('Kapitel 3', now)).toBeNull(); // bloße Zahl
    expect(splitDue('morgen', now)).toBeNull(); // es bliebe kein Text übrig
    expect(splitDue('Morgenrunde planen', now)).toBeNull(); // nur am Ende
    expect(splitDue('Mach es so', now)).toBeNull(); // „so“ ist hier kein Sonntag
    expect(splitDue('Mach es So', now)).toMatchObject({ text: 'Mach es', matched: 'So' });
    expect(splitDue('Abgeben bis do', now)).toMatchObject({ text: 'Abgeben', matched: 'bis do' });
  });
});
