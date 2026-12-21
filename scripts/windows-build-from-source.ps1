# Weile unter Windows aus dem Quellcode bauen (PROD), installieren und starten.
#
# Gegenstück zu macos-build-from-source.sh: Ersatz für den .msi/.exe-Installer aus GitHub, wo
# nicht signierte Downloads nicht ausgeführt werden dürfen (SmartScreen, Richtlinien), aber Rust,
# Node.js, Git und die Visual Studio Build Tools (C++) da sind. Selbst gebaute Dateien tragen
# keine „Aus dem Internet“-Markierung, deshalb prüft SmartScreen sie nicht wie einen Download.
#
#   1. holt den neuesten Stand von main oder einen Release-Tag (beim ersten Mal: git clone)
#   2. baut Weile als PROD (io.weile.desktop – die echte Bibliothek, wie der Installer)
#   3. wartet, bis ein laufendes Weile beendet ist, installiert es still mit dem selbst gebauten
#      Installer (wie der Release-Installer: für den Benutzer, ohne Administratorrechte) und
#      startet es
#
# Aufruf (PowerShell):
#   powershell -ExecutionPolicy Bypass -File windows-build-from-source.ps1 [-Dir PFAD] [-Ref ZWEIG|TAG] [-NoStart]
#
#   -Ref v0.2.0   baut genau dieses Release statt main (Tags siehe git tag bzw. GitHub Releases)
#
# Das Script kann für sich allein liegen (z. B. heruntergeladen); den Quellcode legt es in
# %USERPROFILE%\weile-src ab. Läuft es aus einem Weile-Checkout heraus, nimmt es diesen.
#
# Läuft mit Windows PowerShell 5.1 und PowerShell 7. Die Datei ist UTF-8 mit BOM, sonst liest
# Windows PowerShell 5.1 die Umlaute falsch.

[CmdletBinding()]
param(
  [string]$Dir,
  [string]$Ref,
  [switch]$NoStart,
  [switch]$Help
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 2

$RepoUrl = 'https://github.com/weile-io/weile.git'
$AppId = 'io.weile.desktop'
$ProductName = 'Weile'
$ExeName = 'weile.exe'          # mainBinaryName in tauri.prod.conf.json (TEST: weile-test.exe)

if (-not $Ref) { $Ref = if ($env:WEILE_REF) { $env:WEILE_REF } else { 'main' } }
if (-not $Dir) {
  if ($env:WEILE_SRC_DIR) {
    $Dir = $env:WEILE_SRC_DIR
  } elseif ($PSScriptRoot -and (Test-Path (Join-Path $PSScriptRoot '..\src-tauri\tauri.prod.conf.json'))) {
    $Dir = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
  } else {
    $Dir = Join-Path $env:USERPROFILE 'weile-src'
  }
}
# Absolut machen: Das Script wechselt später in den Ordner; ein relativer Pfad zeigte dann daneben.
$Dir = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Dir)

function Show-Usage {
  Write-Host @"
Weile unter Windows aus dem Quellcode bauen (PROD), installieren und starten.

Aufruf:
  powershell -ExecutionPolicy Bypass -File windows-build-from-source.ps1 [-Dir PFAD] [-Ref REF] [-NoStart]

Optionen:
  -Dir PFAD   Quellcode-Ordner (jetzt: $Dir; auch WEILE_SRC_DIR)
  -Ref REF    Zweig oder Release-Tag statt main, z. B. -Ref v0.2.0 (auch WEILE_REF)
  -NoStart    nur bauen und installieren, nicht starten

Nächstes Update: dasselbe Script erneut ausführen.
"@
}

if ($Help) { Show-Usage; exit 0 }

function Step([string]$Text) { Write-Host ''; Write-Host "==> $Text" -ForegroundColor Cyan }
function Die([string]$Text) { Write-Host "Fehler: $Text" -ForegroundColor Red; exit 1 }
function Warn([string]$Text) { Write-Host "Hinweis: $Text" -ForegroundColor Yellow }

# Externe Programme (git, npm, …) schreiben Fortschritt nach stderr. Windows PowerShell 5.1 macht
# daraus bei ErrorActionPreference=Stop einen Abbruch; deshalb laufen sie hier mit Continue, und
# gezählt wird nur der Exit-Code.
function Invoke-Native([scriptblock]$Block) {
  $saved = $ErrorActionPreference
  $ErrorActionPreference = 'Continue'
  try { & $Block } finally { $ErrorActionPreference = $saved }
}
function Assert-Exit([string]$Text) { if ($LASTEXITCODE -ne 0) { Die $Text } }

function Test-Command([string]$Name) { [bool](Get-Command $Name -ErrorAction SilentlyContinue) }

# npm und npx als .cmd aufrufen: die .ps1-Varianten scheitern an einer strengen
# Ausführungsrichtlinie, auch wenn dieses Script selbst mit Bypass läuft.
function Get-NodeTool([string]$Name) {
  if (Test-Command "$Name.cmd") { return "$Name.cmd" }
  return $Name
}

function Get-WeileProcess { Get-Process -Name ([IO.Path]::GetFileNameWithoutExtension($ExeName)) -ErrorAction SilentlyContinue }

# --- 1. Voraussetzungen -------------------------------------------------------------------------
Step 'Voraussetzungen prüfen'
if ($env:OS -ne 'Windows_NT') { Die 'Dieses Script ist für Windows (für macOS: macos-build-from-source.sh).' }
if (-not (Test-Command git)) { Die 'Git fehlt: https://git-scm.com/download/win (danach ein neues Terminal öffnen).' }
if (-not (Test-Command cargo)) { Die 'Rust fehlt: https://rustup.rs (danach ein neues Terminal öffnen).' }
if (-not (Test-Command node)) { Die 'Node.js fehlt (Version 22 wie in der CI): https://nodejs.org' }
$npm = Get-NodeTool 'npm'
$npx = Get-NodeTool 'npx'
if (-not (Test-Command $npm)) { Die 'npm fehlt (kommt mit Node.js).' }

$rustHost = (Invoke-Native { rustc -vV } | Where-Object { $_ -like 'host:*' }) -replace '^host:\s*', ''
if ($rustHost -notlike '*-pc-windows-msvc') {
  Die "Rust baut für $rustHost; Tauri braucht die MSVC-Toolchain: rustup default stable-msvc"
}

# Linker und Windows SDK kommen aus den Visual Studio Build Tools („Desktopentwicklung mit C++“).
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
$vcComponent = if ($rustHost -like 'aarch64-*') { 'Microsoft.VisualStudio.Component.VC.Tools.ARM64' } else { 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64' }
$vsPath = $null
if (Test-Path $vswhere) {
  $vsPath = Invoke-Native { & $vswhere -latest -products * -requires $vcComponent -property installationPath }
}
if (-not $vsPath) {
  Die "Visual Studio Build Tools mit C++ fehlen ($vcComponent).
       https://visualstudio.microsoft.com/visual-cpp-build-tools/ → Workload 'Desktopentwicklung mit C++'."
}

# WebView2 ist auf Windows 11 und aktuellen Windows 10 dabei; fehlt es, lädt der Installer es nach.
$wv2Key = 'Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
$wv2 = @("HKLM:\SOFTWARE\WOW6432Node\$wv2Key", "HKLM:\SOFTWARE\$wv2Key", "HKCU:\SOFTWARE\$wv2Key") |
  Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $wv2) { Warn 'WebView2 Runtime nicht gefunden; der Installer versucht, sie herunterzuladen.' }

$nodeVersion = (Invoke-Native { node -v }).Trim()
$nodeMajor = [int](($nodeVersion -replace '^v', '').Split('.')[0])
if ($nodeMajor -lt 20) { Die "Node.js $nodeVersion ist zu alt; gebraucht wird 22 (wie in der CI)." }
if ($nodeMajor -lt 22) { Warn "Node.js ${nodeVersion}: die CI baut mit 22; ältere Versionen sind nicht getestet." }
$rustcVersion = ((Invoke-Native { rustc --version }) -split ' ')[1]
$gitVersion = Invoke-Native { git --version }
Write-Host "rustc $rustcVersion ($rustHost), node $nodeVersion, $gitVersion"

# --- 2. Quellcode holen bzw. aktualisieren ------------------------------------------------------
if (Test-Path (Join-Path $Dir '.git')) {
  Step "Quellcode aktualisieren ($Dir, $Ref)"
  Set-Location $Dir
  # Nur Änderungen an versionierten Dateien zählen; node_modules und target sind ignoriert.
  $dirty = Invoke-Native { git status --porcelain --untracked-files=no }
  if ($dirty) {
    Invoke-Native { git status --short --untracked-files=no }
    Die 'Im Quellcode-Ordner gibt es lokale Änderungen. Bitte sichern oder verwerfen (git stash).'
  }
  $before = Invoke-Native { git rev-parse --short HEAD }
  $isTag = Invoke-Native { git ls-remote --tags origin "refs/tags/$Ref" }
  Assert-Exit 'GitHub nicht erreichbar (git ls-remote).'
  $isBranch = if ($isTag) { $null } else { Invoke-Native { git ls-remote --heads origin "refs/heads/$Ref" } }
  if ($isTag) {
    # Release-Tag: genau dieser Stand, ohne Zweig (detached HEAD). Tags ändern sich nicht; weicht
    # ein lokaler Tag gleichen Namens ab, bricht fetch ab statt ihn zu überschreiben.
    Invoke-Native { git fetch --quiet origin "refs/tags/${Ref}:refs/tags/$Ref" }
    Assert-Exit "Der lokale Tag $Ref weicht vom Tag auf GitHub ab. Bitte von Hand prüfen (git tag -d $Ref)."
    Invoke-Native { git checkout --quiet --detach "refs/tags/$Ref" }
    Assert-Exit "git checkout $Ref fehlgeschlagen."
  } elseif ($isBranch) {
    Invoke-Native { git fetch --quiet origin $Ref }
    Assert-Exit "git fetch $Ref fehlgeschlagen."
    Invoke-Native { git show-ref --verify --quiet "refs/heads/$Ref" }
    if ($LASTEXITCODE -eq 0) {
      Invoke-Native { git checkout --quiet $Ref }
    } else {
      Invoke-Native { git checkout --quiet -b $Ref "origin/$Ref" }
    }
    Assert-Exit "git checkout $Ref fehlgeschlagen."
    # Nur vorspulen: eigene Commits auf dem Zweig werden nie überschrieben.
    Invoke-Native { git merge --ff-only --quiet "origin/$Ref" }
    Assert-Exit "Der lokale Zweig $Ref weicht von origin/$Ref ab. Bitte von Hand zusammenführen."
  } else {
    Die "$Ref ist weder ein Zweig noch ein Tag auf GitHub. Releases: git ls-remote --tags $RepoUrl"
  }
  $after = Invoke-Native { git rev-parse --short HEAD }
  if ($before -eq $after) { Write-Host "Schon aktuell: $after" } else { Write-Host "$before → $after" }
} else {
  if ((Test-Path $Dir) -and (Get-ChildItem -Force $Dir | Select-Object -First 1)) {
    Die "$Dir existiert, ist aber kein Git-Checkout."
  }
  Step "Quellcode holen ($RepoUrl → $Dir)"
  # --branch nimmt auch Tags (dann ohne Zweig, detached HEAD).
  Invoke-Native { git clone --quiet --branch $Ref $RepoUrl $Dir 2>$null }
  Assert-Exit "Klonen fehlgeschlagen: Gibt es den Zweig oder Tag ${Ref}? (git ls-remote $RepoUrl)"
  Set-Location $Dir
}
$version = (Get-Content -Raw -Encoding UTF8 'package.json' | ConvertFrom-Json).version
$commit = Invoke-Native { git rev-parse --short HEAD }
$commitDate = Invoke-Native { git log -1 --format=%cd --date=short }
Write-Host "Weile $version, Commit $commit ($commitDate)"

# --- Rust neu genug für diesen Stand? -----------------------------------------------------------
# Abhängigkeiten verlangen eine Mindestversion von Rust (rust-version in ihrem Cargo.toml). Das
# vor dem Bauen prüfen: cargo meldet es sonst erst nach dem Frontend-Build, mitten im Bau.
# Node macht die Auswertung; ConvertFrom-Json in Windows PowerShell 5.1 scheitert an großen Texten.
$rustcNumber = ((Invoke-Native { rustc --version }) -split ' ')[1]
$checkJs = Join-Path ([IO.Path]::GetTempPath()) 'weile-rust-version-check.js'
Set-Content -Encoding ASCII -Path $checkJs -Value @'
const { execFileSync } = require('child_process');
const [rustc, target] = process.argv.slice(2);
let out;
try {
  out = execFileSync('cargo', ['metadata', '--format-version', '1', '--locked', '--filter-platform', target],
    { maxBuffer: 1 << 28, stdio: ['ignore', 'pipe', 'ignore'] });
} catch { console.log('?'); process.exit(0); }
const num = (v) => v.split(/[.-]/).slice(0, 3).map((x) => parseInt(x, 10) || 0);
const cmp = (a, b) => { const x = num(a), y = num(b); for (let i = 0; i < 3; i++) if (x[i] !== y[i]) return x[i] - y[i]; return 0; };
let need = null, who = [];
for (const p of JSON.parse(out).packages) {
  if (!p.rust_version) continue;
  const c = need === null ? 1 : cmp(p.rust_version, need);
  if (c > 0) { need = p.rust_version; who = [p.name]; } else if (c === 0 && !who.includes(p.name)) who.push(p.name);
}
console.log(need && cmp(rustc, need) < 0 ? need + ' ' + who.join(', ') : 'ok');
'@
$rustCheck = Invoke-Native { node $checkJs $rustcNumber $rustHost }
Remove-Item -Force -ErrorAction SilentlyContinue $checkJs
if ($rustCheck -eq '?') {
  Warn 'Mindestversion von Rust nicht ermittelt (cargo metadata); es wird trotzdem gebaut.'
} elseif ($rustCheck -ne 'ok') {
  $need, $who = $rustCheck -split ' ', 2
  Die "Rust $rustcNumber ist zu alt für diesen Stand; gebraucht wird $need (wegen $who).
       Aktualisieren: rustup update stable – dann das Script erneut starten."
}

# --- Bibliothek nicht neuer als dieser Stand? ---------------------------------------------------
# Eine Bibliothek, die eine neuere Weile schon geöffnet hat, kann eine ältere nicht öffnen (sie
# meldet dann einen Fehler). Das vor dem Bauen prüfen, statt Minuten umsonst zu bauen.
# Schema = Zahl der Migrationen (db.rs: SCHEMA_VERSION = MIGRATIONS.len()).
$codeSchema = @(Select-String -Path 'crates\weile-core\src\db.rs' -SimpleMatch 'include_str!("../migrations/').Count
# Tauri: app_config_dir und app_data_dir sind unter Windows %APPDATA%\<identifier>.
$support = Join-Path $env:APPDATA $AppId
$libDir = $support
$locationFile = Join-Path $support 'location.json'
if (Test-Path $locationFile) {
  try {
    $loc = Get-Content -Raw -Encoding UTF8 $locationFile | ConvertFrom-Json
    if ($loc.PSObject.Properties['dir'] -and $loc.dir) { $libDir = $loc.dir }
  } catch { }
}
$db = Join-Path $libDir 'weile.db'
if ((Test-Path $db) -and $codeSchema -gt 0) {
  # PRAGMA user_version steht im Dateikopf der Datenbank (Bytes 60–63, big-endian); so geht es
  # ohne sqlite3, das unter Windows meist fehlt. Läuft Weile gerade und ist die letzte Migration
  # noch nicht aus dem WAL zurückgeschrieben, ist der Wert womöglich zu alt; dann meldet eben Weile
  # selbst den Fehler beim Start und lässt die Bibliothek unverändert.
  $libSchema = $null
  try {
    $fs = [IO.File]::Open($db, 'Open', 'Read', 'ReadWrite')
    try {
      $buf = New-Object byte[] 64
      if ($fs.Read($buf, 0, 64) -eq 64) {
        $libSchema = ([int]$buf[60] -shl 24) -bor ([int]$buf[61] -shl 16) -bor ([int]$buf[62] -shl 8) -bor [int]$buf[63]
      }
    } finally { $fs.Dispose() }
  } catch { }
  if ($null -ne $libSchema -and $libSchema -gt $codeSchema) {
    Die "Die Bibliothek ($libDir) hat Schema $libSchema, $Ref kennt nur Schema $codeSchema.
       Eine neuere Weile hat sie schon geöffnet; $Ref könnte sie nicht öffnen.
       Entweder einen neueren Stand bauen (z. B. ohne -Ref) oder eine Sicherung aus
       $libDir\backups zurückspielen (Daten seit der Sicherung gingen verloren)."
  }
  $shown = if ($null -ne $libSchema) { $libSchema } else { '?' }
  Write-Host "Bibliothek: Schema $shown, dieser Stand: Schema $codeSchema"
}

# --- 3. Bauen -----------------------------------------------------------------------------------
Step 'Abhängigkeiten installieren (npm ci)'
Invoke-Native { & $npm ci --no-audit --no-fund }
Assert-Exit 'npm ci fehlgeschlagen.'

Step 'Weile als PROD bauen (dauert beim ersten Mal einige Minuten)'
# Nur der NSIS-Installer (.exe): er installiert ohne Administratorrechte für den Benutzer, wie der
# Release-Installer. Das .msi braucht es nicht.
Invoke-Native { & $npx tauri build --config src-tauri/tauri.prod.conf.json --bundles nsis }
Assert-Exit 'Der Build ist fehlgeschlagen; die Ursache steht in den Meldungen darüber.'

$bundleDir = Join-Path $Dir 'target\release\bundle\nsis'
$installer = Get-ChildItem -Path $bundleDir -Filter "${ProductName}_${version}_*-setup.exe" -ErrorAction SilentlyContinue |
  Sort-Object LastWriteTime -Descending | Select-Object -First 1
if (-not $installer) { Die "Gebauter Installer nicht gefunden: $bundleDir\${ProductName}_${version}_*-setup.exe" }
# PROD-Prüfung: Die TEST-Konfiguration hieße „Weile Test“ und baute weile-test.exe.
if (-not (Test-Path (Join-Path $Dir "target\release\$ExeName"))) {
  Die "target\release\$ExeName fehlt – gebaut wurde nicht PROD ($AppId). Abbruch."
}
Write-Host "Installer: $($installer.FullName)"

# --- 4. Laufendes Weile beenden, installieren ---------------------------------------------------
Step 'Installieren'
if (Get-WeileProcess) {
  # Von außen lässt sich Weile nicht sauber beenden: Schließen legt es nur in den Infobereich.
  # Hart beenden kommt nicht in Frage (Weile soll seine Bibliothek selbst sauber schließen), und
  # der Installer würde es im stillen Modus hart beenden. Deshalb: warten.
  Write-Host 'Weile läuft. Bitte jetzt beenden: Symbol im Infobereich (Taskleiste) → Beenden.'
  Write-Host 'Das Script wartet bis zu 2 Minuten …'
  for ($i = 0; $i -lt 240 -and (Get-WeileProcess); $i++) { Start-Sleep -Milliseconds 500 }
  if (Get-WeileProcess) { Die 'Weile läuft noch. Bitte über den Infobereich beenden und das Script erneut starten.' }
}

# Installer aufheben: der zuletzt installierte bleibt als previous liegen, zum Zurückgehen.
$keep = Join-Path $Dir '.installers'
New-Item -ItemType Directory -Force -Path $keep | Out-Null
$current = Join-Path $keep 'Weile-current-setup.exe'
$previous = Join-Path $keep 'Weile-previous-setup.exe'
if (Test-Path $current) { Move-Item -Force $current $previous }
Copy-Item -Force $installer.FullName $current

# /S = still; installiert für den aktuellen Benutzer (ohne UAC) und ersetzt eine vorige Version.
$proc = Start-Process -FilePath $installer.FullName -ArgumentList '/S' -Wait -PassThru
if ($proc.ExitCode -ne 0) { Die "Der Installer endete mit Code $($proc.ExitCode)." }

# Installationsort aus dem Uninstall-Eintrag, sonst der übliche Ort des Tauri-NSIS-Installers.
$installed = $null
$uninstall = Get-ChildItem 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall' -ErrorAction SilentlyContinue |
  ForEach-Object { Get-ItemProperty $_.PSPath } |
  Where-Object { $_.PSObject.Properties['DisplayName'] -and $_.DisplayName -eq $ProductName } |
  Select-Object -First 1
if ($uninstall -and $uninstall.PSObject.Properties['InstallLocation'] -and $uninstall.InstallLocation) {
  $installed = Join-Path ($uninstall.InstallLocation.Trim('"')) $ExeName
}
if (-not $installed -or -not (Test-Path $installed)) { $installed = Join-Path $env:LOCALAPPDATA "$ProductName\$ExeName" }
if (-not (Test-Path $installed)) { Die "Installiert, aber $ExeName nicht gefunden (gesucht: $installed)." }
Write-Host "Installiert: Weile $version ($commit) → $installed"
if (Test-Path $previous) { Write-Host "Zurück zur vorigen Version: $previous ausführen." }

# Ein .msi aus GitHub installiert für alle Benutzer nach Programme; dann gäbe es Weile zweimal.
$machineWide = @($env:ProgramFiles, ${env:ProgramFiles(x86)}) | Where-Object { $_ } |
  ForEach-Object { Join-Path $_ "$ProductName\$ExeName" } | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($machineWide) {
  Warn "Es gibt zusätzlich $machineWide (z. B. aus dem .msi). Beide nutzen dieselbe Bibliothek; die ältere bitte unter Einstellungen → Apps deinstallieren, sonst startet das Startmenü evtl. die falsche."
}

# --- 5. Starten ---------------------------------------------------------------------------------
if (-not $NoStart) {
  Step 'Weile starten'
  Start-Process -FilePath $installed
}
Write-Host ''
Write-Host 'Fertig. Nächstes Update: dasselbe Script erneut ausführen.'
