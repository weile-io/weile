import { fireEvent, render, screen } from '@testing-library/react';
import { createMemoryApi } from '../api/memory';
import { App } from '../App';
import { isMac, isTyping, keyLabel, SHORTCUTS } from '../lib/keys';
import { appMenu } from '../test/menu';

vi.mock('../editor/Editor', () => ({ Editor: () => <div data-testid="editor" /> }));

const BASE = new Date(2026, 11, 6, 14, 0).getTime();

async function app() {
  const api = createMemoryApi(() => BASE);
  await api.createDocument('Europe/Berlin', BASE);
  render(<App api={api} now={() => BASE} />);
  await screen.findByRole('searchbox', { name: 'Suchen' });
  return api;
}

describe('Beschriftung', () => {
  it('macOS mit Symbolen, sonst Strg/Umschalt', () => {
    expect(keyLabel('Mod+K', true)).toBe('⌘K');
    expect(keyLabel('Mod+Shift+H', true)).toBe('⌘⇧H');
    expect(keyLabel('Mod+K', false)).toBe('Strg+K');
    expect(keyLabel('Mod+Shift+H', false)).toBe('Strg+Umschalt+H');
    expect(keyLabel('Esc', false)).toBe('Esc');
  });

  it('erkennt die Plattform', () => {
    expect(isMac({ platform: 'MacIntel', userAgent: '' })).toBe(true);
    expect(isMac({ platform: '', userAgent: 'Mozilla/5.0 (iPad; …)' })).toBe(true);
    expect(isMac({ platform: 'Win32', userAgent: 'Windows' })).toBe(false);
    expect(isMac({ platform: 'Linux x86_64', userAgent: '' })).toBe(false);
  });

  it('isTyping', () => {
    const div = document.createElement('div');
    div.contentEditable = 'true';
    expect(isTyping(document.createElement('input'))).toBe(true);
    expect(isTyping(document.createElement('button'))).toBe(false);
    expect(isTyping(null)).toBe(false);
  });
});

describe('Tastenkürzel', () => {
  it('Strg+/ zeigt die Übersicht; Esc, Knopf und Strg+/ schließen; Fokus kehrt zurück', async () => {
    await app();
    const plus = screen.getByRole('button', { name: '+ Neu' });
    plus.focus();
    fireEvent.keyDown(window, { key: '/', ctrlKey: true });
    const dialog = screen.getByRole('dialog', { name: 'Tastenkürzel' });
    expect(dialog.querySelectorAll('.ctx-help__row')).toHaveLength(SHORTCUTS.length);
    expect(screen.getByText('Neues Dokument')).toBeInTheDocument();
    fireEvent.keyDown(screen.getByRole('button', { name: 'Schließen' }), { key: 'Escape' });
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(plus).toHaveFocus();
    expect(screen.getByRole('searchbox')).toBeInTheDocument(); // Esc navigiert nicht weg

    fireEvent.keyDown(window, { key: '/', metaKey: true });
    fireEvent.keyDown(window, { key: '/', metaKey: true });
    expect(screen.queryByRole('dialog')).toBeNull();
    fireEvent.keyDown(window, { key: '/', ctrlKey: true });
    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'a' }); // andere Tasten: bleibt offen
    fireEvent.click(screen.getByRole('button', { name: 'Schließen' }));
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('über die Palette erreichbar; Hintergrund schließt; Palette und Hilfe wechseln', async () => {
    await app();
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    fireEvent.click(screen.getByRole('option', { name: /Tastenkürzel anzeigen/ }));
    expect(screen.getByRole('dialog', { name: 'Tastenkürzel' })).toBeInTheDocument();
    fireEvent.mouseDown(screen.getByRole('dialog'));
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    fireEvent.mouseDown(document.querySelector('.ctx-palette__backdrop')!);
    expect(screen.queryByRole('dialog')).toBeNull();

    fireEvent.keyDown(window, { key: 'k', ctrlKey: true });
    fireEvent.keyDown(window, { key: '/', ctrlKey: true }); // wechselt direkt
    expect(screen.getByRole('dialog', { name: 'Tastenkürzel' })).toBeInTheDocument();
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true, shiftKey: true }); // nicht unser Kürzel
    expect(screen.getByRole('dialog', { name: 'Tastenkürzel' })).toBeInTheDocument();
  });

  it('„/“ springt ins Suchfeld, aber nicht beim Tippen', async () => {
    await app();
    const field = screen.getByRole('searchbox', { name: 'Suchen' });
    fireEvent.keyDown(document.body, { key: '/' });
    expect(field).toHaveFocus();
    const other = document.createElement('input');
    document.body.appendChild(other);
    other.focus();
    fireEvent.keyDown(other, { key: '/' });
    expect(other).toHaveFocus();
    other.remove();
  });

  it('Kopfleiste zeigt die Kürzel der Plattform', async () => {
    await app();
    await appMenu('Papierkorb'); // auf der Timeline gibt es den Knopf nicht
    const label = keyLabel('Mod+K');
    expect(await screen.findByRole('button', { name: new RegExp(`Suchen … ${label.replace('+', '\\+')}`) })).toBeInTheDocument();
  });
});
