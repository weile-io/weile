import { useState } from 'react';
import type { ProjectLink, WeileApi } from '../api/types';
import { Logo } from '../components/Logo';
import licenseText from '../../LICENSE?raw';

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
    api.openProjectLink(which).catch((e) => onError(`Link nicht geöffnet: ${String(e)}`));
  };

  return (
    <main className="wl-trash wl-about" aria-label="Über Weile">
      <h1 className="wl-trash__title">Über Weile</h1>

      <section className="wl-about__head">
        <Logo size={56} />
        <div>
          <p className="wl-about__name">Weile</p>
          <p className="wl-hint">Version {__APP_VERSION__}</p>
          <p>Notizen, bei denen der Zeitpunkt zählt.</p>
        </div>
      </section>

      <section className="wl-about__group" aria-labelledby="wl-about-license">
        <h2 id="wl-about-license" className="wl-tasks__heading">Lizenz</h2>
        <p>Copyright © 2026 Philipp Wöhrl</p>
        <p>
          Weile ist freie Software: Du darfst sie unter den Bedingungen der GNU Affero General Public
          License, wie von der Free Software Foundation veröffentlicht, weitergeben und/oder ändern,
          entweder gemäß Version 3 der Lizenz oder (nach deiner Wahl) jeder späteren Version.
        </p>
        <p>
          Weile wird <strong>ohne jede Gewährleistung</strong> bereitgestellt, sogar ohne die
          stillschweigende Gewährleistung der Marktreife oder der Eignung für einen bestimmten Zweck.
          Einzelheiten stehen in der Lizenz.
        </p>
        <p className="wl-hint">
          Maßgeblich ist der englische Lizenztext; die Sätze hier geben ihn sinngemäß wieder. Name und
          Logo „Weile“ fallen nicht unter die Lizenz.
        </p>
        <div className="wl-about__actions">
          <button
            type="button"
            className="wl-btn"
            aria-expanded={showLicense}
            aria-controls="wl-about-license-text"
            onClick={() => setShowLicense((v) => !v)}
          >
            {showLicense ? 'Lizenztext ausblenden' : 'Lizenztext anzeigen'}
          </button>
          <button type="button" className="wl-btn" onClick={() => open('license')}>
            Lizenz auf gnu.org
          </button>
        </div>
        {showLicense && (
          <pre id="wl-about-license-text" className="wl-about__license" tabIndex={0} aria-label="Lizenztext (englisch)">
            {licenseText}
          </pre>
        )}
      </section>

      <section className="wl-about__group" aria-labelledby="wl-about-source">
        <h2 id="wl-about-source" className="wl-tasks__heading">Quellcode</h2>
        <p>
          Der vollständige Quellcode von Weile ist öffentlich. Wer eine geänderte Fassung weitergibt oder
          anderen über ein Netzwerk zur Verfügung stellt, muss deren Quellcode ebenfalls unter dieser
          Lizenz anbieten.
        </p>
        <div className="wl-about__actions">
          <button type="button" className="wl-btn" onClick={() => open('source')}>
            Quellcode auf GitHub
          </button>
          <button type="button" className="wl-btn" onClick={() => open('website')}>
            weile.io
          </button>
        </div>
      </section>

      <section className="wl-about__group" aria-labelledby="wl-about-thirdparty">
        <h2 id="wl-about-thirdparty" className="wl-tasks__heading">Verwendete Software</h2>
        <p>
          Weile baut auf Open-Source-Software auf, unter anderem Tauri, React, BlockNote und SQLite. Für
          diese Teile gelten ihre eigenen Lizenzen.
        </p>
      </section>
    </main>
  );
}
