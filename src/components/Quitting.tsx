import { t } from '../i18n';
import { useQuitting } from '../lib/quit';

/** Liegt beim Beenden über allem, auch über Dialogen, und hält Klicks ab. Neben der App, nicht darin (`inert`). */
export function Quitting() {
  return (
    useQuitting() && (
      <div className="wl-quitting" role="status">
        <p>{t('Weile wird beendet …')}</p>
      </div>
    )
  );
}
