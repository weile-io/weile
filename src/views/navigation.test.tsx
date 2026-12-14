import { act, fireEvent, render, screen } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import { App } from '../App';
import { docLinkStore } from '../editor/docLinkStore';

vi.mock('../editor/Editor', () => ({
  Editor: (props: { documentId: string }) => <div data-testid="editor">editor:{props.documentId}</div>,
}));

const NOW = new Date(2026, 11, 6, 14, 0).getTime();

describe('Verlauf (zurück/vor)', () => {
  // Zwei Navigationen im selben Tick: Früher rechnete die zweite mit der Position aus dem
  // Render-Zeitpunkt, der Stapel war danach zu kurz und die Oberfläche stürzte ab.
  it('zwei Links im selben Tick: die zweite Notiz ist offen, zurück führt zur ersten', async () => {
    const api = createMemoryApi(() => NOW);
    const a = await api.createDocument('Europe/Berlin', NOW - 3600_000);
    await api.setTitle(a.id, 'Erste');
    const b = await api.createDocument('Europe/Berlin', NOW - 7200_000);
    await api.setTitle(b.id, 'Zweite');
    render(<App api={api} now={() => NOW} />);
    await screen.findByRole('button', { name: /Erste/ });

    act(() => {
      docLinkStore.open(a.id);
      docLinkStore.open(b.id);
    });
    expect((await screen.findByTestId('editor')).textContent).toBe(`editor:${b.id}`);

    fireEvent.keyDown(window, { key: '[', ctrlKey: true });
    expect((await screen.findByTestId('editor')).textContent).toBe(`editor:${a.id}`);
  });
});
