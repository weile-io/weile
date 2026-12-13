import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { createApi } from './api';
import { App } from './App';
import { DocWindow } from './DocWindow';
import './styles.css';

/** Notizfenster (Kennung `doc-<id>`, siehe src-tauri/src/windows.rs) oder Hauptfenster. */
async function windowKind(): Promise<{ docId: string } | null> {
  if (!('__TAURI_INTERNALS__' in window)) return null;
  const { getCurrentWindow } = await import('@tauri-apps/api/window');
  const label = getCurrentWindow().label;
  return label.startsWith('doc-') ? { docId: label.slice(4) } : null;
}

Promise.all([createApi(), windowKind()]).then(async ([api, kind]) => {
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
            void win.onCloseRequested(() => handler()).then((u) => (gone ? u() : (off = u)));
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
