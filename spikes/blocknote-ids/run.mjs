// Spike: Wie verhält sich BlockNote mit Block-IDs bei typischen Bearbeitungen?
// Startet den Vite-Dev-Server, führt echte Tastatur-Interaktionen in Chromium aus
// und protokolliert IDs vorher/nachher. Ausgabe: Markdown-Tabelle auf stdout.
import { spawn } from 'node:child_process';
import { createRequire } from 'node:module';
const require = createRequire(import.meta.url);
const { chromium } = require(process.env.PLAYWRIGHT_PATH || 'playwright');

const URL = 'http://localhost:5199/';
const server = spawn('npx', ['vite', '--port', '5199', '--strictPort'], { stdio: 'pipe', detached: true });
await new Promise((res, rej) => {
  server.stdout.on('data', (d) => d.toString().includes('Local') && res());
  server.on('exit', rej);
  setTimeout(() => rej(new Error('vite timeout')), 30000);
});

const browser = await chromium.launch();
const context = await browser.newContext();
await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin: URL });
const page = await context.newPage();
page.setDefaultTimeout(8000);
page.on('pageerror', (e) => console.error('PAGEERROR', e.message));

const snap = () => page.evaluate(() => {
  const out = [];
  const text = (b) => (Array.isArray(b.content) ? b.content.map((c) => c.text ?? '').join('') : '');
  const walk = (bs, depth) => bs.forEach((b) => { out.push({ id: b.id, type: b.type, text: text(b), depth }); walk(b.children, depth + 1); });
  walk(window.editor.document, 0);
  return out;
});
const fmt = (s) => s.map((b) => `${b.id.slice(0, 8)}:${'  '.repeat(b.depth)}${b.type === 'paragraph' ? '' : b.type + ' '}"${b.text}"`).join(' · ');

// Setzt den Cursor in den Block, dessen Text `text` ist, an Offset `offset`.
async function caret(text, offset) {
  await page.evaluate(([text, offset]) => {
    const find = (bs) => { for (const b of bs) { const t = Array.isArray(b.content) ? b.content.map((c) => c.text ?? '').join('') : ''; if (t === text) return b; const r = find(b.children); if (r) return r; } };
    const b = find(window.editor.document);
    window.editor.focus();
    window.editor.setTextCursorPosition(b, 'start');
    const view = window.editor.prosemirrorView;
    const { state } = view;
    const pos = state.selection.from + offset;
    view.dispatch(state.tr.setSelection(state.selection.constructor.near(state.doc.resolve(pos))));
  }, [text, offset]);
}

const results = [];
async function scenario(name, action) {
  console.error('>>', name);
  try {
  await page.goto(URL);
  await page.waitForFunction(() => window.editor && window.editor.document.length > 0);
  const before = await snap();
  await page.evaluate(() => { window.changes = []; });
  await action();
  await page.waitForTimeout(150);
  const after = await snap();
  const changes = await page.evaluate(() => window.changes);
  const ids = after.map((b) => b.id);
  const dup = ids.length !== new Set(ids).size;
  results.push({ name, before: fmt(before), after: fmt(after), changes: changes.map((c) => `${c.type}:${c.id.slice(0, 8)}${c.source ? '(' + c.source + ')' : ''}`).join(', '), dup });
  } catch (e) { console.error('FAIL', name, e.message.split('\n')[0]); results.push({ name, before: '-', after: 'FEHLER: ' + e.message.split('\n')[0], changes: '', dup: false }); }
}

await scenario('Teilen: Enter mitten in „Hallo| Welt“', async () => { await caret('Hallo Welt', 5); await page.keyboard.press('Enter'); });
await scenario('Teilen: Enter am Anfang von „|Hallo Welt“', async () => { await caret('Hallo Welt', 0); await page.keyboard.press('Enter'); });
await scenario('Teilen: Enter am Ende von „Hallo Welt|“', async () => { await caret('Hallo Welt', 10); await page.keyboard.press('Enter'); });
await scenario('Zusammenführen: Backspace am Anfang von „|Zweiter Absatz“', async () => { await caret('Zweiter Absatz', 0); await page.keyboard.press('Backspace'); });
await scenario('Zusammenführen: Delete am Ende von „Hallo Welt|“', async () => { await caret('Hallo Welt', 10); await page.keyboard.press('Delete'); });
await scenario('Ausrücken: Shift+Tab in „Kind A1“', async () => { await caret('Kind A1', 0); await page.keyboard.press('Shift+Tab'); });
await scenario('Typ ändern: „# “ am Anfang tippen', async () => { await caret('Zweiter Absatz', 0); await page.keyboard.type('# '); });
await scenario('Verschieben: moveBlocksDown auf „Hallo Welt“', async () => { await caret('Hallo Welt', 0); await page.evaluate(() => window.editor.moveBlocksDown()); });
await scenario('Löschen + Undo: „Zweiter Absatz“ entfernen, dann Strg+Z', async () => {
  await page.evaluate(() => window.editor.removeBlocks([window.editor.document[1].id]));
  await caret('Hallo Welt', 0); await page.keyboard.press('Control+z');
});
await scenario('Kopieren & Einfügen: Text von „Hallo Welt“ (Strg+A, Strg+C) ans Ende von „Kind A1“', async () => {
  await caret('Hallo Welt', 0); await page.keyboard.press('Control+a'); await page.keyboard.press('Control+c');
  await caret('Kind A1', 7); await page.keyboard.press('Control+v');
});
await scenario('Ausschneiden & Einfügen: „Zweiter Absatz“ (Block markieren, Strg+X, ans Ende)', async () => {
  await caret('Zweiter Absatz', 0); await page.keyboard.press('Shift+End'); await page.keyboard.press('Control+x');
  await caret('Kind A1', 7); await page.keyboard.press('Enter'); await page.keyboard.press('Control+v');
});

console.log('| Szenario | Vorher | Nachher | getChanges() | doppelte IDs |\n|---|---|---|---|---|');
for (const r of results) console.log(`| ${r.name} | ${r.before} | ${r.after} | ${r.changes} | ${r.dup ? '**ja**' : 'nein'} |`);

await browser.close();
process.kill(-server.pid);
