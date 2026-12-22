// Was nach dem Neuladen der Oberfläche noch zu sagen ist (Beitritt, Wiederherstellen). Nicht in der
// Bibliothek: Es gilt nur für dieses Fenster, und die Bibliothek ist danach eine andere.

import { useEffect, useState } from 'react';

export function keepForReload(key: string, value: unknown) {
  try {
    sessionStorage.setItem(key, JSON.stringify(value));
  } catch {
    // Dann fehlt nur der Hinweis.
  }
}

/** Was vor dem Neuladen gemerkt wurde, einmal; die Funktion vergisst es. */
export function useKept<T>(key: string): [T | null, () => void] {
  const [kept, setKept] = useState<T | null>(() => {
    try {
      return JSON.parse(sessionStorage.getItem(key) ?? 'null') as T | null;
    } catch {
      return null;
    }
  });
  useEffect(() => {
    try {
      sessionStorage.removeItem(key);
    } catch {
      // siehe oben
    }
  }, [key]);
  return [kept, () => setKept(null)];
}
