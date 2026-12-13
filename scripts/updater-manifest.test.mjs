import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { buildManifest, keysFor, main } from './updater-manifest.mjs';

const BASE = 'https://github.com/pwoehrl/weile-releases/releases/download/v0.2.0';
const ASSETS = [
  { name: 'Weile_0.2.0_universal.app.tar.gz', signature: 'sig-mac\n' },
  { name: 'Weile_0.2.0_amd64.AppImage', signature: 'sig-appimage' },
  { name: 'Weile_0.2.0_amd64.deb', signature: 'sig-deb' },
  { name: 'Weile_0.2.0_x64-setup.exe', signature: 'sig-nsis' },
  { name: 'Weile_0.2.0_x64_en-US.msi', signature: 'sig-msi' },
];
const input = (assets = ASSETS) => ({ version: '0.2.0', notes: 'Neu', pubDate: '2026-12-13T20:00:00Z', baseUrl: BASE, assets });

describe('updater-manifest', () => {
  it('ordnet jedes Paket den Schlüsseln des Updater-Plugins zu', () => {
    const m = buildManifest(input());
    expect(m.version).toBe('0.2.0');
    expect(m.notes).toBe('Neu');
    expect(m.pub_date).toBe('2026-12-13T20:00:00Z');
    expect(Object.keys(m.platforms).sort()).toEqual(
      [
        'darwin-aarch64',
        'darwin-aarch64-app',
        'darwin-x86_64',
        'darwin-x86_64-app',
        'linux-x86_64',
        'linux-x86_64-appimage',
        'linux-x86_64-deb',
        'windows-x86_64',
        'windows-x86_64-msi',
        'windows-x86_64-nsis',
      ].sort(),
    );
    expect(m.platforms['darwin-aarch64']).toEqual({ signature: 'sig-mac', url: `${BASE}/Weile_0.2.0_universal.app.tar.gz` });
    expect(m.platforms['linux-x86_64'].url).toBe(`${BASE}/Weile_0.2.0_amd64.AppImage`);
    expect(m.platforms['linux-x86_64-deb'].signature).toBe('sig-deb');
    expect(m.platforms['windows-x86_64'].url).toBe(`${BASE}/Weile_0.2.0_x64-setup.exe`);
    expect(m.platforms['windows-x86_64-msi'].url).toBe(`${BASE}/Weile_0.2.0_x64_en-US.msi`);
  });

  it('ignoriert Dateien, die keine Updater-Pakete sind', () => {
    expect(keysFor('Weile_0.2.0_universal.dmg')).toBeNull();
    expect(keysFor('latest.json')).toBeNull();
    const m = buildManifest(input([...ASSETS, { name: 'Weile_0.2.0_universal.dmg', signature: 'x' }]));
    expect(Object.values(m.platforms).some((p) => p.url.endsWith('.dmg'))).toBe(false);
  });

  it('bricht bei fehlenden Plattformen, falscher Architektur, Version oder Signatur ab', () => {
    expect(() => buildManifest(input(ASSETS.filter((a) => !a.name.endsWith('.exe'))))).toThrow(
      'Kein Update für: windows-x86_64',
    );
    expect(() => keysFor('Weile_0.2.0_aarch64.AppImage')).toThrow(/x86_64 fehlt/);
    expect(() => keysFor('Weile.app.tar.gz')).toThrow(/universal fehlt/);
    expect(() => buildManifest({ ...input(), version: 'v0.2.0' })).toThrow(/Ungültige Version/);
    expect(() => buildManifest({ ...input(), baseUrl: 'http://x' })).toThrow(/https/);
    expect(() =>
      buildManifest(input([...ASSETS.slice(1), { name: 'Weile_0.1.0_universal.app.tar.gz', signature: 's' }])),
    ).toThrow(/Version 0.2.0 fehlt/);
    expect(() => buildManifest(input([{ ...ASSETS[0], signature: ' \n' }, ...ASSETS.slice(1)]))).toThrow(
      /Signatur ist leer/,
    );
    expect(() =>
      buildManifest(input([...ASSETS, { name: 'Weile_0.2.0_x86_64.AppImage', signature: 's' }])),
    ).toThrow(/linux-x86_64 doppelt/);
  });

  it('liest die Signaturen aus einem Ordner (Kommandozeile)', () => {
    const dir = mkdtempSync(join(tmpdir(), 'weile-manifest-'));
    try {
      for (const a of ASSETS) writeFileSync(join(dir, `${a.name}.sig`), a.signature);
      writeFileSync(join(dir, 'Weile_0.2.0_universal.dmg'), 'kein sig');
      const notes = join(dir, 'notes.txt');
      writeFileSync(notes, '  Hinweise  \n');
      const out = JSON.parse(
        main(['--dir', dir, '--version', '0.2.0', '--base-url', `${BASE}/`, '--notes-file', notes], new Date(Date.UTC(2026, 11, 13, 20, 0, 0, 123))),
      );
      expect(out.notes).toBe('Hinweise');
      expect(out.pub_date).toBe('2026-12-13T20:00:00Z');
      expect(out.platforms['linux-x86_64'].url).toBe(`${BASE}/Weile_0.2.0_amd64.AppImage`);
      expect(() => main(['--dir', dir])).toThrow(/Aufruf/);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});
