import { quickTaskBlocks, taskContent } from './quickTask';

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
});
