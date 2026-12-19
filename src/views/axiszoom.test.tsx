import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import type { BlockJson } from '../api/types';
import { App } from '../App';
import { DAY } from '../lib/time';
import { AXIS_ZOOM_SETTING } from '../lib/timeline';

vi.mock('../editor/Editor', () => ({
  Editor: (props: { initialBlocks: BlockJson[] }) => <div data-testid="editor" data-blocks={props.initialBlocks.length} />,
}));

const NOW = new Date(2026, 11, 6, 14, 0).getTime();

/** Notizen über gut ein Jahr verteilt: alle 10 Tage eine. */
async function year() {
  const api = createMemoryApi(() => NOW);
  for (let i = 0; i < 40; i++) {
    const m = await api.createDocument('Europe/Berlin', NOW - i * 10 * DAY - 3_600_000);
    await api.setTitle(m.id, `Notiz ${i}`);
  }
  return api;
}

describe('Zoomstufen der Zeitachse', () => {
  it('startet mit „Monat“: Punkte nur für den Ausschnitt, keine Balken', async () => {
    const api = await year();
    render(<App api={api} now={() => NOW} />);
    await screen.findByRole('button', { name: /Notiz 0/ });
    expect(screen.getByRole('button', { name: 'Monat' })).toHaveAttribute('aria-pressed', 'true');
    // 31 Tage ab heute: die Notizen von heute, vor 10, 20 und 30 Tagen.
    expect(document.querySelectorAll('.wl-axis__dot')).toHaveLength(4);
    expect(document.querySelector('.wl-axis__bar')).toBeNull();
  });

  it('„Jahr“ zeigt Wochenbalken und wird gemerkt', async () => {
    const api = await year();
    const { unmount } = render(<App api={api} now={() => NOW} />);
    await screen.findByRole('button', { name: /Notiz 0/ });
    fireEvent.click(screen.getByRole('button', { name: 'Jahr' }));
    expect(screen.getByRole('button', { name: 'Jahr' })).toHaveAttribute('aria-pressed', 'true');
    expect(document.querySelector('.wl-axis__dot')).toBeNull();
    expect(document.querySelectorAll('.wl-axis__bar').length).toBeGreaterThan(30);
    expect(screen.getByText('Balken = Notizen je Woche')).toBeInTheDocument();
    await waitFor(async () => expect(await api.getSetting(AXIS_ZOOM_SETTING)).toBe('year'));

    unmount();
    render(<App api={api} now={() => NOW} />);
    await screen.findByRole('button', { name: /Notiz 0/ });
    await waitFor(() => expect(screen.getByRole('button', { name: 'Jahr' })).toHaveAttribute('aria-pressed', 'true'));
  });

  it('„Alles“ reicht bis zur ältesten Notiz', async () => {
    const api = await year();
    render(<App api={api} now={() => NOW} />);
    await screen.findByRole('button', { name: /Notiz 0/ });
    fireEvent.click(screen.getByRole('button', { name: 'Alles' }));
    const ends = document.querySelectorAll('.wl-axis__end');
    expect(ends[ends.length - 1].textContent).toBe('Di., 11. Nov. 2025'); // 390 Tage zurück
  });
});
