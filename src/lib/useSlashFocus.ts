import { useEffect, type RefObject } from 'react';
import { isTyping } from './keys';

/** „/“ springt ins Suchfeld der Ansicht (wenn nicht gerade getippt wird). */
export function useSlashFocus(field: RefObject<HTMLInputElement | null>): void {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === '/' && !e.metaKey && !e.ctrlKey && !e.altKey && !isTyping(e.target) && field.current) {
        e.preventDefault();
        field.current.focus();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [field]);
}
