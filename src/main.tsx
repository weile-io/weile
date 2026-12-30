import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { createApi } from './api';
import { openLinksInBrowser } from './api/tauri';
import { App } from './App';
import { DocWindow } from './DocWindow';
import { resolveLang, setLang } from './i18n';
import './styles.css';

/** Notizfenster (Kennung `doc-<id>`, siehe src-tauri/src/windows.rs) oder Hauptfenster. */
async function windowKind(): Promise<{ docId: string } | null> {
  if (!('__TAURI_INTERNALS__' in window)) return null;
  const { getCurrentWindow } = await import('@tauri-apps/api/window');
  const label = getCurrentWindow().label;
  return label.startsWith('doc-') ? { docId: label.slice(4) } : null;
}

if ('__TAURI_INTERNALS__' in window) openLinksInBrowser();

Promise.all([createApi(), windowKind()]).then(async ([api, kind]) => {
  // Sprache vor dem ersten Rendern setzen (F24); scheitert das, bleibt es bei Deutsch.
  try {
    const { choice, system } = await api.language();
    setLang(resolveLang(choice, system), system);
  } catch (e) {
    console.error('Sprache:', e);
  }
  const root = createRoot(document.getElementById('root')!);
  if (kind) {
    const { getCurrentWindow } = await import('@tauri-apps/api/window');
    const win = getCurrentWindow();
    root.render(
      <StrictMode>
        <DocWindow
          api={api}
          id={kind.docId}
          onClose={() => win.close().catch((e) => console.error('Fenster schließen:', e))}
          onCloseRequested={(handler) => {
            let off: (() => void) | null = null;
            let gone = false;
            void win.onCloseRequested(async (e) => {
              if (!(await handler())) e.preventDefault();
            }).then((u) => (gone ? u() : (off = u)));
            return () => {
              gone = true;
              off?.();
            };
          }}
        />
      </StrictMode>,
    );
    return;
  }
  root.render(
    <StrictMode>
      <App api={api} />
    </StrictMode>,
  );
});
