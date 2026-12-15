import { fireEvent, render, screen, within } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import { App } from '../App';
import { appMenu } from '../test/menu';
import pkg from '../../package.json';

vi.mock('../editor/Editor', () => ({
  Editor: () => <div data-testid="editor" />,
}));

const BASE = new Date(2026, 11, 6, 14, 0).getTime();

function setup() {
  const api = createMemoryApi(() => BASE);
  const opened: string[] = [];
  api.openProjectLink = vi.fn(async (which) => {
    opened.push(which);
  });
  render(<App api={api} now={() => BASE} />);
  return { api, opened };
}

describe('Über Weile', () => {
  it('ist über das „…“-Menü erreichbar und zeigt Version, Copyright und Lizenz', async () => {
    setup();
    await appMenu('Über Weile');
    const view = await screen.findByRole('main', { name: 'Über Weile' });
    expect(within(view).getByText(`Version ${pkg.version}`)).toBeInTheDocument();
    expect(within(view).getByText('Copyright © 2026 Philipp Wöhrl')).toBeInTheDocument();
    expect(within(view).getByText(/GNU Affero General Public\s+License/)).toBeInTheDocument();
    expect(within(view).getByText(/ohne jede Gewährleistung/)).toBeInTheDocument();
    // Die Kopfleiste nennt die Ansicht.
    expect(within(screen.getByRole('navigation', { name: 'Bereiche' })).getByText('Über Weile')).toHaveAttribute(
      'aria-current',
      'page',
    );
  });

  it('zeigt den eingebetteten Lizenztext und blendet ihn wieder aus', async () => {
    setup();
    await appMenu('Über Weile');
    const toggle = await screen.findByRole('button', { name: 'Lizenztext anzeigen' });
    expect(toggle).toHaveAttribute('aria-expanded', 'false');
    fireEvent.click(toggle);
    const text = screen.getByLabelText('Lizenztext (englisch)');
    expect(text.textContent).toContain('GNU AFFERO GENERAL PUBLIC LICENSE');
    expect(text.textContent).toContain('Version 3, 19 November 2007');
    fireEvent.click(screen.getByRole('button', { name: 'Lizenztext ausblenden' }));
    expect(screen.queryByLabelText('Lizenztext (englisch)')).not.toBeInTheDocument();
  });

  it('öffnet nur die festen Projektadressen', async () => {
    const { opened } = setup();
    await appMenu('Über Weile');
    fireEvent.click(await screen.findByRole('button', { name: 'Quellcode auf GitHub' }));
    fireEvent.click(screen.getByRole('button', { name: 'Lizenz auf gnu.org' }));
    fireEvent.click(screen.getByRole('button', { name: 'weile.io' }));
    expect(opened).toEqual(['source', 'license', 'website']);
  });

  it('meldet, wenn ein Link nicht geöffnet werden kann', async () => {
    const { api } = setup();
    api.openProjectLink = vi.fn(async () => {
      throw new Error('kein Browser');
    });
    await appMenu('Über Weile');
    fireEvent.click(await screen.findByRole('button', { name: 'weile.io' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('Link nicht geöffnet: Error: kein Browser');
  });

  it('ist in der Befehlspalette zu finden', async () => {
    setup();
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    const input = await screen.findByRole('combobox');
    fireEvent.change(input, { target: { value: 'Über' } });
    fireEvent.click(await screen.findByRole('option', { name: /Über Weile/ }));
    expect(await screen.findByRole('main', { name: 'Über Weile' })).toBeInTheDocument();
  });
});
