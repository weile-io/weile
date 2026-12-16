#!/usr/bin/env node
// Hilfen für den Release-Workflow (.github/workflows/release.yml), ohne Abhängigkeiten.
//
//   node scripts/release.mjs check            Versionen in package.json, tauri.conf.json und den
//                                             Cargo.toml stimmen überein (läuft in der CI).
//   node scripts/release.mjs check v0.1.0     zusätzlich: Tag passt zur Version, und CHANGELOG.md
//                                             hat für sie einen Abschnitt mit Datum.
//   node scripts/release.mjs notes 0.1.0      Abschnitt dieser Version aus CHANGELOG.md (Release-Text).

import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');

/** Dateien mit Versionsnummer, relativ zum Repository. */
export const VERSION_FILES = [
  'package.json',
  'src-tauri/tauri.conf.json',
  'src-tauri/Cargo.toml',
  'crates/weile-core/Cargo.toml',
  'crates/weile-mcp/Cargo.toml',
];

/** Version aus dem Inhalt einer Datei (JSON-Feld `version` oder `version = "…"` im `[package]`). */
export function readVersion(path, text) {
  if (path.endsWith('.json')) return JSON.parse(text).version ?? null;
  const pkg = text.split(/^\[/m).find((s) => s.startsWith('package]'));
  return pkg?.match(/^version\s*=\s*"([^"]+)"/m)?.[1] ?? null;
}

/** Fehler, wenn die Versionen nicht übereinstimmen; sonst die gemeinsame Version. */
export function commonVersion(versions) {
  const distinct = [...new Set(Object.values(versions))];
  if (distinct.length !== 1 || !distinct[0]) {
    const list = Object.entries(versions)
      .map(([f, v]) => `  ${f}: ${v ?? '(keine)'}`)
      .join('\n');
    throw new Error(`Versionen stimmen nicht überein:\n${list}`);
  }
  return distinct[0];
}

const HEADING = /^## \[([^\]]+)\](.*)$/;

/** Abschnitt einer Version aus dem Changelog (ohne Überschrift) und ihr Datum, sonst `null`. */
export function changelogSection(changelog, version) {
  const lines = changelog.split(/\r?\n/);
  const start = lines.findIndex((l) => HEADING.exec(l)?.[1] === version);
  if (start < 0) return null;
  let end = lines.findIndex((l, i) => i > start && (HEADING.test(l) || /^\[[^\]]+\]:\s/.test(l)));
  if (end < 0) end = lines.length;
  const date = HEADING.exec(lines[start])[2].match(/\d{4}-\d{2}-\d{2}/)?.[0] ?? null;
  return { date, body: lines.slice(start + 1, end).join('\n').trim() };
}

/** Prüft Tag (`v1.2.3`), Version und Changelog; liefert die Version oder wirft. */
export function checkRelease(tag, version, changelog) {
  if (tag !== `v${version}`) throw new Error(`Tag ${tag} passt nicht zur Version ${version} (erwartet v${version})`);
  const section = changelogSection(changelog, version);
  if (!section) throw new Error(`CHANGELOG.md hat keinen Abschnitt „## [${version}] - JJJJ-MM-TT“`);
  if (!section.date) throw new Error(`Der Abschnitt ${version} in CHANGELOG.md hat kein Datum (JJJJ-MM-TT)`);
  if (!section.body) throw new Error(`Der Abschnitt ${version} in CHANGELOG.md ist leer`);
  return version;
}

function read(rel) {
  return readFileSync(join(root, rel), 'utf8');
}

function versions() {
  return Object.fromEntries(VERSION_FILES.map((f) => [f, readVersion(f, read(f))]));
}

function main([cmd, arg]) {
  if (cmd === 'check') {
    const version = commonVersion(versions());
    if (arg) checkRelease(arg, version, read('CHANGELOG.md'));
    console.log(arg ? `${arg}: Version und Changelog in Ordnung` : `Version ${version} überall gleich`);
  } else if (cmd === 'notes' && arg) {
    const section = changelogSection(read('CHANGELOG.md'), arg);
    if (!section) throw new Error(`Kein Abschnitt für ${arg} in CHANGELOG.md`);
    console.log(section.body);
  } else {
    throw new Error('Aufruf: release.mjs check [vX.Y.Z] | notes X.Y.Z');
  }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  try {
    main(process.argv.slice(2));
  } catch (e) {
    console.error(e.message);
    process.exit(1);
  }
}
