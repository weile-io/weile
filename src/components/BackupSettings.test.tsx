import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMemoryApi } from '../api/memory';
import type { BackupStatus } from '../api/types';
import { App } from '../App';
import { BackupSettings, formatSize } from './BackupSettings';

const NOW = new Date(2026, 11, 13, 12, 5).getTime();

function desktop(initial: Partial<BackupStatus> = {}) {
  const api = createMemoryApi(() => NOW);
  let status: BackupStatus = {
    dir: '/daten/backups',
    isDefault: true,
    backups: [
      { fileName: 'b2.db', createdAt: NOW - 3_600_000, size: 2_500_000, reason: 'daily' },
      { fileName: 'b1.db', createdAt: NOW - 86_400_000 * 2, size: 900, reason: 'beforeMigration' },
    ],
    warnings: [],
    second: null,
    ...initial,
  };
  api.backupStatus = vi.fn(async () => status);
  api.backupNow = vi.fn(async () => {
    status = { ...status, backups: [{ fileName: 'b3.db', createdAt: NOW, size: 4096, reason: 'manual' }, ...status.backups] };
    return status;
  });
  api.restoreBackup = vi.fn(async () => {});
  api.chooseBackupDir = vi.fn(async () => (status = { ...status, dir: '/extern', isDefault: false }));
  api.resetBackupDir = vi.fn(async () => (status = { ...status, dir: '/daten/backups', isDefault: true }));
  api.clearBackupWarnings = vi.fn(async () => {});
  api.chooseSecondBackupDir = vi.fn(
    async () =>
      (status = {
        ...status,
        second: { dir: '/Users/a/Dropbox/Weile', service: 'Dropbox', newestAt: NOW, stale: false, error: null },
      }),
  );
  api.resetSecondBackupDir = vi.fn(async () => (status = { ...status, second: null }));
  return api;
}

const SECOND = { dir: '/Users/a/Dropbox/Weile', service: 'Dropbox', newestAt: NOW - 3_600_000, stale: false, error: null };

describe('BackupSettings', () => {
  it('zeigt nichts in der Browser-Vorschau', async () => {
    const api = createMemoryApi(() => NOW);
    const { container } = render(<BackupSettings api={api} />);
    await waitFor(() => expect(container).toBeEmptyDOMElement());
  });

  it('zeigt das letzte Backup, sichert von Hand und wechselt den Ordner', async () => {
    const api = desktop();
    render(<BackupSettings api={api} />);
    expect(await screen.findByText(/Letztes Backup:/)).toHaveTextContent('(täglich, geprüft)');
    expect(screen.getByText('/daten/backups')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Standard' })).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: 'Jetzt sichern' }));
    await waitFor(() => expect(screen.getByText(/Letztes Backup:/)).toHaveTextContent('(von Hand, geprüft)'));
    expect(screen.getByText('Alle Backups (3)')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Ordner wählen …' }));
    expect(await screen.findByText('/extern')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Standard' }));
    expect(await screen.findByText('/daten/backups')).toBeInTheDocument();
  });

  it('Wiederherstellen erst nach Bestätigung, danach neu laden', async () => {
    const api = desktop();
    const onRestored = vi.fn();
    render(<BackupSettings api={api} onRestored={onRestored} />);
    fireEvent.click(await screen.findByText('Alle Backups (2)'));
    const rows = screen.getAllByRole('listitem');
    expect(rows[1]).toHaveTextContent('vor Aktualisierung · 900 B');
    fireEvent.click(within(rows[1]).getByRole('button', { name: 'Wiederherstellen …' }));
    fireEvent.click(within(rows[1]).getByRole('button', { name: 'Abbrechen' }));
    expect(api.restoreBackup).not.toHaveBeenCalled();
    fireEvent.click(within(rows[1]).getByRole('button', { name: 'Wiederherstellen …' }));
    fireEvent.click(within(rows[1]).getByRole('button', { name: 'Ja, wiederherstellen' }));
    await waitFor(() => expect(onRestored).toHaveBeenCalledOnce());
    expect(api.restoreBackup).toHaveBeenCalledWith('b1.db');
  });

  it('meldet Fehler und Warnungen', async () => {
    const api = desktop({ warnings: ['Tägliches Backup fehlgeschlagen: Platte voll'] });
    api.restoreBackup = vi.fn(async () => Promise.reject(new Error('kaputt')));
    render(<BackupSettings api={api} onRestored={() => {}} />);
    expect(await screen.findByText('Tägliches Backup fehlgeschlagen: Platte voll')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Meldungen ausblenden' }));
    await waitFor(() => expect(screen.queryByText(/Platte voll/)).toBeNull());
    fireEvent.click(screen.getByText('Alle Backups (2)'));
    fireEvent.click(screen.getAllByRole('button', { name: 'Wiederherstellen …' })[0]);
    fireEvent.click(screen.getByRole('button', { name: 'Ja, wiederherstellen' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('kaputt');
  });

  it('formatiert Größen', () => {
    expect(formatSize(900)).toBe('900 B');
    expect(formatSize(4096)).toBe('4 KB');
    expect(formatSize(2_500_000)).toBe('2,4 MB');
  });

  it('die App meldet ein fehlgeschlagenes Backup beim Start und führt zur Ansicht „Backups“', async () => {
    const api = desktop({ warnings: ['Tägliches Backup fehlgeschlagen: Platte voll'] });
    render(<App api={api} now={() => NOW} />);
    expect(await screen.findByText('Tägliches Backup fehlgeschlagen: Platte voll')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Backups öffnen' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Backups' })).toBeInTheDocument();
    expect(screen.getByText(/Letztes Backup:/)).toBeInTheDocument();
  });

  it('eigene Ansicht über das Menü; in der Browser-Vorschau mit Hinweis', async () => {
    const api = createMemoryApi(() => NOW);
    render(<App api={api} now={() => NOW} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Weitere Aktionen' }));
    fireEvent.click(screen.getByRole('menuitem', { name: 'Backups' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Backups' })).toBeInTheDocument();
    expect(await screen.findByText('Backups gibt es nur in der Desktop-App.')).toBeInTheDocument();
  });

  describe('Zweiter Sicherungsort', () => {
    it('ohne Ordner: Erklärung und Knopf zum Wählen', async () => {
      const api = desktop();
      render(<BackupSettings api={api} />);
      const section = await screen.findByRole('group', { name: 'Zweiter Sicherungsort' });
      expect(section).toHaveTextContent('Schützt, wenn die Festplatte ausfällt.');
      fireEvent.click(within(section).getByRole('button', { name: 'Zweiten Sicherungsort wählen …' }));
      expect(await within(section).findByText('/Users/a/Dropbox/Weile')).toBeInTheDocument();
      expect(api.chooseSecondBackupDir).toHaveBeenCalledOnce();
    });

    it('zeigt Dienst und letzte Kopie', async () => {
      const api = desktop({ second: SECOND });
      render(<BackupSettings api={api} />);
      const section = await screen.findByRole('group', { name: 'Zweiter Sicherungsort' });
      expect(section).toHaveTextContent('Wird von Dropbox hochgeladen.');
      expect(section).toHaveTextContent('Letzte Kopie:');
      expect(within(section).queryByRole('alert')).toBeNull();
    });

    it('veraltet: deutlicher Hinweis', async () => {
      const api = desktop({ second: { ...SECOND, newestAt: NOW - 4 * 86_400_000, stale: true } });
      render(<BackupSettings api={api} />);
      const section = await screen.findByRole('group', { name: 'Zweiter Sicherungsort' });
      expect(within(section).getByRole('alert')).toHaveTextContent('Seit mehr als 3 Tagen keine Kopie am zweiten Sicherungsort.');
    });

    it('zeigt einen Fehler', async () => {
      const api = desktop({ second: { ...SECOND, newestAt: null, stale: true, error: 'Zweiter Sicherungsort nicht erreichbar: /x' } });
      render(<BackupSettings api={api} />);
      const section = await screen.findByRole('group', { name: 'Zweiter Sicherungsort' });
      expect(section).toHaveTextContent('Zweiter Sicherungsort nicht erreichbar: /x');
      expect(section).toHaveTextContent('Noch keine Kopie.');
    });

    it('Entfernen schaltet ab, die Dateien bleiben', async () => {
      const api = desktop({ second: SECOND });
      render(<BackupSettings api={api} />);
      const section = await screen.findByRole('group', { name: 'Zweiter Sicherungsort' });
      expect(section).toHaveTextContent('Die Dateien im Ordner bleiben');
      fireEvent.click(within(section).getByRole('button', { name: 'Entfernen' }));
      await waitFor(() => expect(api.resetSecondBackupDir).toHaveBeenCalledOnce());
      expect(await within(section).findByRole('button', { name: 'Zweiten Sicherungsort wählen …' })).toBeInTheDocument();
    });
  });
});
