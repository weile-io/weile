import { useState } from 'react';
import type { ProjectLink, WeileApi } from '../api/types';
import { Logo } from '../components/Logo';
import licenseText from '../../LICENSE?raw';
import { getLang, t } from '../i18n';

interface Props {
  api: WeileApi;
  onError: (message: string) => void;
}

/**
 * „Über Weile“: Version, Copyright und Lizenz. Die AGPL verlangt von Programmen mit Bedienoberfläche,
 * dass sie Copyright, fehlende Gewährleistung und die Lizenz samt Weg zum Lizenztext anzeigen
 * („Appropriate Legal Notices“, Abschnitt 0 und 5d). Der Lizenztext ist eingebettet, damit er auch
 * ohne Netz lesbar ist.
 */
export function AboutView({ api, onError }: Props) {
  const [showLicense, setShowLicense] = useState(false);
  const open = (which: ProjectLink) => {
    api.openProjectLink(which).catch((e) => onError(t('Link nicht geöffnet: {e}', { e: String(e) })));
  };

  return (
    <main className="wl-trash wl-about" aria-label={t('Über Weile')}>
      <h1 className="wl-trash__title">{t('Über Weile')}</h1>

      <section className="wl-about__head">
        <Logo size={56} />
        <div>
          <p className="wl-about__name">Weile</p>
          <p className="wl-hint">{t('Version {version}', { version: __APP_VERSION__ })}</p>
          <p>{t('Notizen, bei denen der Zeitpunkt zählt.')}</p>
        </div>
      </section>

      <section className="wl-about__group" aria-labelledby="wl-about-license">
        <h2 id="wl-about-license" className="wl-tasks__heading">
          {t('Lizenz')}
        </h2>
        <p>Copyright © 2026 Philipp Wöhrl</p>
        <p>
          {t(
            'Weile ist freie Software: Du darfst sie unter den Bedingungen der GNU Affero General Public License, wie von der Free Software Foundation veröffentlicht, weitergeben und/oder ändern, entweder gemäß Version 3 der Lizenz oder (nach deiner Wahl) jeder späteren Version.',
          )}
        </p>
        <p>
          {t('Weile wird')} <strong>{t('ohne jede Gewährleistung')}</strong>
          {getLang() === 'de' ? ' ' : ''}
          {t(
            'bereitgestellt, sogar ohne die stillschweigende Gewährleistung der Marktreife oder der Eignung für einen bestimmten Zweck. Einzelheiten stehen in der Lizenz.',
          )}
        </p>
        <p className="wl-hint">
          {t(
            'Maßgeblich ist der englische Lizenztext; die Sätze hier geben ihn sinngemäß wieder. Name und Logo „Weile“ fallen nicht unter die Lizenz.',
          )}
        </p>
        <div className="wl-about__actions">
          <button
            type="button"
            className="wl-btn"
            aria-expanded={showLicense}
            aria-controls="wl-about-license-text"
            onClick={() => setShowLicense((v) => !v)}
          >
            {showLicense ? t('Lizenztext ausblenden') : t('Lizenztext anzeigen')}
          </button>
          <button type="button" className="wl-btn" onClick={() => open('license')}>
            {t('Lizenz auf gnu.org')}
          </button>
        </div>
        {showLicense && (
          <pre id="wl-about-license-text" className="wl-about__license" tabIndex={0} aria-label={t('Lizenztext (englisch)')}>
            {licenseText}
          </pre>
        )}
      </section>

      <section className="wl-about__group" aria-labelledby="wl-about-source">
        <h2 id="wl-about-source" className="wl-tasks__heading">
          {t('Quellcode')}
        </h2>
        <p>
          {t(
            'Der vollständige Quellcode von Weile ist öffentlich. Wer eine geänderte Fassung weitergibt oder anderen über ein Netzwerk zur Verfügung stellt, muss deren Quellcode ebenfalls unter dieser Lizenz anbieten.',
          )}
        </p>
        <div className="wl-about__actions">
          <button type="button" className="wl-btn" onClick={() => open('source')}>
            {t('Quellcode auf GitHub')}
          </button>
          <button type="button" className="wl-btn" onClick={() => open('website')}>
            weile.io
          </button>
        </div>
      </section>

      <section className="wl-about__group" aria-labelledby="wl-about-thirdparty">
        <h2 id="wl-about-thirdparty" className="wl-tasks__heading">
          {t('Verwendete Software')}
        </h2>
        <p>
          {t(
            'Weile baut auf Open-Source-Software auf, unter anderem Tauri, React, BlockNote und SQLite. Für diese Teile gelten ihre eigenen Lizenzen.',
          )}
        </p>
      </section>
    </main>
  );
}
