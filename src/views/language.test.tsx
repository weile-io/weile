import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import { App } from '../App';
import { setLang } from '../i18n';
import { appMenu, chooseFromMenu } from '../test/menu';

vi.mock('../editor/Editor', () => ({
  Editor: () => <div data-testid="editor" />,
}));

const BASE = new Date(2026, 11, 6, 14, 0).getTime();

afterEach(() => setLang('de'));

describe('Englische Oberfläche (F24)', () => {
  it('zeigt die App auf Englisch', async () => {
    setLang('en', 'en-US');
    const api = createMemoryApi(() => BASE);
    await api.createDocument('Europe/Berlin', BASE);
    render(<App api={api} now={() => BASE} />);
    expect(await screen.findByRole('button', { name: 'Tasks' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'People' })).toBeInTheDocument();
    expect(screen.getByRole('searchbox', { name: 'Search' })).toBeInTheDocument();
    await chooseFromMenu('More actions', /^Settings/);
    expect(await screen.findByRole('heading', { name: 'Settings', level: 1 })).toBeInTheDocument();
  });

  it('wechselt die Sprache in den Einstellungen sofort und speichert die Wahl', async () => {
    const api = createMemoryApi(() => BASE);
    render(<App api={api} now={() => BASE} />);
    await appMenu(/^Einstellungen/);
    const select = await screen.findByRole('combobox', { name: /Oberfläche/ });
    expect(select).toHaveValue('system');
    fireEvent.change(select, { target: { value: 'en' } });
    expect(await screen.findByRole('heading', { name: 'Settings', level: 1 })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Tasks' })).toBeInTheDocument();
    expect(api.calls).toContain('setLanguage:en');
    expect(await api.language()).toMatchObject({ choice: 'en' });

    fireEvent.change(screen.getByRole('combobox', { name: /Interface/ }), { target: { value: 'de' } });
    await waitFor(() => expect(screen.getByRole('heading', { name: 'Einstellungen', level: 1 })).toBeInTheDocument());
  });
});
