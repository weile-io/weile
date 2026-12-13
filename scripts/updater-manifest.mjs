#!/usr/bin/env node
// Erzeugt die `latest.json` für den Updater (F25) aus den Signaturdateien eines Releases.
//
//   node scripts/updater-manifest.mjs --dir sigs --version 0.2.0 \
//     --base-url https://github.com/OWNER/REPO/releases/download/v0.2.0 [--notes-file notes.txt]
//
// `--dir` enthält die `.sig`-Dateien der Updater-Pakete (`*.AppImage.sig`, `*.deb.sig`,
// `*.app.tar.gz.sig`, `*.msi.sig`, `*-setup.exe.sig`); das Paket selbst heißt wie die Datei ohne
// `.sig` und liegt unter `--base-url`. Fehlt eine Plattform, bricht das Skript ab: Ein Release
// ohne Update für alle Systeme soll nicht veröffentlicht werden.
//
// Schlüssel wie im Updater-Plugin: Es sucht `{os}-{arch}-{installer}`, dann `{os}-{arch}`
// (tauri-plugin-updater 2.14, `get_urls`). Der macOS-Build ist universell und dient beiden Arten.

import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

/** Plattformen, für die jedes Release ein Update haben muss. */
export const REQUIRED = ['darwin-aarch64', 'darwin-x86_64', 'linux-x86_64', 'windows-x86_64'];

const X64 = /(amd64|x86_64|x64)/;

/** Updater-Paket → Schlüssel in `platforms`; `null` für Dateien, die kein Updater-Paket sind. */
export function keysFor(name) {
  const need = (re, what) => {
    if (!re.test(name)) throw new Error(`${name}: ${what} fehlt im Namen`);
  };
  if (name.endsWith('.app.tar.gz')) {
    need(/universal/, 'universal');
    return ['darwin-aarch64', 'darwin-x86_64', 'darwin-aarch64-app', 'darwin-x86_64-app'];
  }
  if (name.endsWith('.AppImage')) {
    need(X64, 'x86_64');
    return ['linux-x86_64', 'linux-x86_64-appimage'];
  }
  if (name.endsWith('.deb')) {
    need(X64, 'x86_64');
    return ['linux-x86_64-deb'];
  }
  if (name.endsWith('.rpm')) {
    need(X64, 'x86_64');
    return ['linux-x86_64-rpm'];
  }
  if (name.endsWith('-setup.exe')) {
    need(X64, 'x64');
    // NSIS als Standard: installiert ohne Administratorrechte.
    return ['windows-x86_64', 'windows-x86_64-nsis'];
  }
  if (name.endsWith('.msi')) {
    need(X64, 'x64');
    return ['windows-x86_64-msi'];
  }
  return null;
}

/**
 * @param {{ version: string, notes?: string, pubDate: string, baseUrl: string,
 *           assets: { name: string, signature: string }[] }} input
 */
export function buildManifest({ version, notes = '', pubDate, baseUrl, assets }) {
  if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error(`Ungültige Version: ${version}`);
  if (!/^https:\/\//.test(baseUrl)) throw new Error(`Adresse muss mit https:// beginnen: ${baseUrl}`);
  const base = baseUrl.replace(/\/+$/, '');
  const platforms = {};
  for (const { name, signature } of assets) {
    const keys = keysFor(name);
    if (!keys) continue;
    if (!name.includes(version)) throw new Error(`${name}: Version ${version} fehlt im Namen`);
    const sig = signature.trim();
    if (!sig) throw new Error(`${name}: Signatur ist leer`);
    for (const key of keys) {
      if (platforms[key]) throw new Error(`${key} doppelt: ${name} und ${platforms[key].url}`);
      platforms[key] = { signature: sig, url: `${base}/${encodeURIComponent(name)}` };
    }
  }
  const missing = REQUIRED.filter((k) => !platforms[k]);
  if (missing.length) throw new Error(`Kein Update für: ${missing.join(', ')}`);
  return { version, notes, pub_date: pubDate, platforms };
}

function arg(args, flag) {
  const i = args.indexOf(flag);
  return i >= 0 ? args[i + 1] : undefined;
}

export function main(args, now = new Date()) {
  const dir = arg(args, '--dir');
  const version = arg(args, '--version');
  const baseUrl = arg(args, '--base-url');
  if (!dir || !version || !baseUrl) {
    throw new Error('Aufruf: --dir DIR --version X.Y.Z --base-url URL [--notes-file DATEI]');
  }
  const notesFile = arg(args, '--notes-file');
  const assets = readdirSync(dir)
    .filter((f) => f.endsWith('.sig'))
    .map((f) => ({ name: f.slice(0, -'.sig'.length), signature: readFileSync(join(dir, f), 'utf8') }));
  const manifest = buildManifest({
    version,
    notes: notesFile ? readFileSync(notesFile, 'utf8').trim() : '',
    pubDate: now.toISOString().replace(/\.\d{3}Z$/, 'Z'),
    baseUrl,
    assets,
  });
  return JSON.stringify(manifest, null, 2) + '\n';
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  try {
    process.stdout.write(main(process.argv.slice(2)));
  } catch (e) {
    console.error(`updater-manifest: ${e.message}`);
    process.exit(1);
  }
}
