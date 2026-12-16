#!/usr/bin/env bash
# Weile auf einem Mac aus dem Quellcode bauen (PROD), installieren und starten.
#
# Ersatz für den .dmg-Installer, wo nicht signierte Downloads nicht geöffnet werden dürfen, aber
# Rust, Node und die Xcode Command Line Tools da sind. Selbst gebaute Programme tragen kein
# Quarantäne-Attribut, deshalb prüft Gatekeeper sie beim Start nicht wie einen Download.
#
#   1. holt den neuesten Stand von main (beim ersten Mal: git clone)
#   2. baut Weile als PROD (io.weile.desktop – die echte Bibliothek, wie der Installer)
#   3. beendet ein laufendes Weile, ersetzt ~/Applications/Weile.app und startet es
#
# Aufruf:  bash macos-build-from-source.sh [--dir PFAD] [--ref ZWEIG] [--no-start]
#
# Das Script kann für sich allein liegen (z. B. heruntergeladen); den Quellcode legt es in
# ~/weile-src ab. Läuft es aus einem Weile-Checkout heraus, nimmt es diesen.

set -euo pipefail

REPO_URL="https://github.com/weile-io/weile.git"
APP_ID="io.weile.desktop"
APP_NAME="Weile.app"
REF="${WEILE_REF:-main}"
APPS_DIR="${WEILE_APPS_DIR:-$HOME/Applications}"
START=1

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
if [ -f "$here/../src-tauri/tauri.prod.conf.json" ]; then
  SRC_DIR="${WEILE_SRC_DIR:-$(cd "$here/.." && pwd)}"
else
  SRC_DIR="${WEILE_SRC_DIR:-$HOME/weile-src}"
fi

usage() {
  sed -n '2,16p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
  echo
  echo "Optionen:"
  echo "  --dir PFAD   Quellcode-Ordner (jetzt: $SRC_DIR; auch WEILE_SRC_DIR)"
  echo "  --ref ZWEIG  Zweig statt main (auch WEILE_REF)"
  echo "  --no-start   nur bauen und installieren, nicht starten"
  echo "  Zielordner der App: $APPS_DIR (WEILE_APPS_DIR)"
}

while [ $# -gt 0 ]; do
  case "$1" in
    --dir) SRC_DIR="${2:?--dir braucht einen Pfad}"; shift 2 ;;
    --ref) REF="${2:?--ref braucht einen Zweig}"; shift 2 ;;
    --no-start) START=0; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "Unbekannte Option: $1" >&2; usage >&2; exit 2 ;;
  esac
done

step() { printf '\n\033[1m==> %s\033[0m\n' "$*"; }
die() { printf '\033[31mFehler:\033[0m %s\n' "$*" >&2; exit 1; }
warn() { printf '\033[33mHinweis:\033[0m %s\n' "$*" >&2; }

# --- 1. Voraussetzungen -------------------------------------------------------------------------
step "Voraussetzungen prüfen"
[ "$(uname -s)" = "Darwin" ] || die "Dieses Script ist für macOS."
xcode-select -p >/dev/null 2>&1 || die "Xcode Command Line Tools fehlen: xcode-select --install"
command -v git >/dev/null || die "git fehlt (kommt mit den Xcode Command Line Tools)."
command -v cargo >/dev/null || die "Rust fehlt: https://rustup.rs (danach ein neues Terminal öffnen)."
command -v node >/dev/null || die "Node.js fehlt (Version 22 wie in der CI): https://nodejs.org"
command -v npm >/dev/null || die "npm fehlt (kommt mit Node.js)."
node_major="$(node -p 'process.versions.node.split(".")[0]')"
[ "$node_major" -ge 20 ] || die "Node.js $(node -v) ist zu alt; gebraucht wird 22 (wie in der CI)."
[ "$node_major" -ge 22 ] || warn "Node.js $(node -v): die CI baut mit 22; ältere Versionen sind nicht getestet."
echo "rustc $(rustc --version | cut -d' ' -f2), node $(node -v), $(git --version)"

# --- 2. Quellcode holen bzw. aktualisieren ------------------------------------------------------
if [ -d "$SRC_DIR/.git" ]; then
  step "Quellcode aktualisieren ($SRC_DIR, $REF)"
  cd "$SRC_DIR"
  # Nur Änderungen an versionierten Dateien zählen; node_modules und target sind ignoriert.
  if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
    git status --short --untracked-files=no
    die "Im Quellcode-Ordner gibt es lokale Änderungen. Bitte sichern oder verwerfen (git stash)."
  fi
  before="$(git rev-parse --short HEAD)"
  git fetch --quiet origin "$REF"
  if git show-ref --verify --quiet "refs/heads/$REF"; then
    git checkout --quiet "$REF"
  else
    git checkout --quiet -b "$REF" "origin/$REF"
  fi
  # Nur vorspulen: eigene Commits auf dem Zweig werden nie überschrieben.
  git merge --ff-only --quiet "origin/$REF" \
    || die "Der lokale Zweig $REF weicht von origin/$REF ab. Bitte von Hand zusammenführen."
  after="$(git rev-parse --short HEAD)"
  if [ "$before" = "$after" ]; then echo "Schon aktuell: $after"; else echo "$before → $after"; fi
else
  [ ! -e "$SRC_DIR" ] || [ -z "$(ls -A "$SRC_DIR")" ] || die "$SRC_DIR existiert, ist aber kein Git-Checkout."
  step "Quellcode holen ($REPO_URL → $SRC_DIR)"
  git clone --quiet --branch "$REF" "$REPO_URL" "$SRC_DIR"
  cd "$SRC_DIR"
fi
version="$(node -p 'require("./package.json").version')"
commit="$(git rev-parse --short HEAD)"
echo "Weile $version, Commit $commit ($(git log -1 --format=%cd --date=short))"

# --- 3. Bauen -----------------------------------------------------------------------------------
step "Abhängigkeiten installieren (npm ci)"
npm ci --no-audit --no-fund

step "Weile als PROD bauen (dauert beim ersten Mal einige Minuten)"
# Nur das .app-Bundle: ein .dmg braucht es nicht und sein Bau steuert den Finder fern.
npx tauri build --config src-tauri/tauri.prod.conf.json --bundles app

built="$SRC_DIR/target/release/bundle/macos/$APP_NAME"
[ -d "$built" ] || die "Gebaute App nicht gefunden: $built"
built_id="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$built/Contents/Info.plist")"
[ "$built_id" = "$APP_ID" ] || die "Gebaut wurde $built_id statt $APP_ID (PROD). Abbruch."
codesign --verify --deep "$built" 2>/dev/null \
  || warn "codesign --verify meldet ein Problem; auf Apple Silicon startet die App dann womöglich nicht."

# --- 4. Laufendes Weile beenden, installieren ---------------------------------------------------
target="$APPS_DIR/$APP_NAME"
step "Installieren nach $target"
if pgrep -x weile >/dev/null; then
  echo "Weile läuft – wird beendet (wie über das Menü Beenden) …"
  osascript -e "tell application id \"$APP_ID\" to quit" >/dev/null 2>&1 || true
  for _ in $(seq 1 30); do pgrep -x weile >/dev/null || break; sleep 0.5; done
  # Nicht hart beenden: Weile soll seine Bibliothek selbst sauber schließen.
  ! pgrep -x weile >/dev/null || die "Weile läuft noch. Bitte über das Menü beenden und das Script erneut starten."
fi
mkdir -p "$APPS_DIR"
if [ -d "$target" ]; then
  # Die vorige Version bleibt im Quellcode-Ordner liegen (nicht in Programme, sonst gäbe es zwei
  # Apps mit derselben Kennung).
  rm -rf "$SRC_DIR/.previous-app"
  mkdir -p "$SRC_DIR/.previous-app"
  mv "$target" "$SRC_DIR/.previous-app/$APP_NAME"
  echo "Vorige Version gesichert: $SRC_DIR/.previous-app/$APP_NAME"
fi
ditto "$built" "$target"
echo "Installiert: Weile $version ($commit)"
if [ -d "/Applications/$APP_NAME" ] && [ "$APPS_DIR" != "/Applications" ]; then
  warn "Es gibt zusätzlich /Applications/$APP_NAME (z. B. aus dem Installer). Beide nutzen dieselbe Bibliothek; die ältere bitte löschen, sonst startet Spotlight evtl. die falsche."
fi

# --- 5. Starten ---------------------------------------------------------------------------------
if [ "$START" -eq 1 ]; then
  step "Weile starten"
  open "$target"
fi
echo
echo "Fertig. Nächstes Update: dasselbe Script erneut ausführen."
