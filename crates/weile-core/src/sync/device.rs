//! Gerätekennung (Sync-Etappe 1): Sie steht in `device.json` im Konfigurationsordner der App,
//! nicht in der Datenbank. So bleibt eine kopierte Datenbank von ihrem Ursprungsgerät getrennt:
//! Vorhandene Versionen behalten ihr Gerät, neue bekommen die Kennung des Geräts, auf dem die
//! Kopie geöffnet wird.
//!
//! Eine verlorene oder kaputte Kennung ist harmlos, solange Sync noch nicht eingeschaltet ist;
//! sie wird dann einfach neu erzeugt.

use std::path::Path;

use rusqlite::OpenFlags;
use serde::{Deserialize, Serialize};

use super::log::vector_of;
use crate::{library, tr, Error, Result, Store};

pub const DEVICE_FILE: &str = "device.json";
/// So viele frühere Kennungen merkt sich `device.json` höchstens.
const MAX_FORMER: usize = 10;

/// Inhalt von `device.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeviceFile {
    device_id: String,
    /// Frühere Kennungen dieses Geräts, älteste zuerst. Seine Sicherungen tragen ihr Kürzel.
    #[serde(default)]
    former_ids: Vec<String>,
}

/// Liefert die Gerätekennung aus `device.json`. Fehlt die Datei oder ist ihr Inhalt unbrauchbar,
/// wird eine neue UUID v7 erzeugt und atomar geschrieben. Der Konfigurationsordner wird bei Bedarf
/// angelegt. Lässt sich die Datei nur gerade nicht lesen, bleibt sie, und es gibt einen Fehler.
pub fn load_or_create(config_dir: &Path) -> Result<String> {
    match read(config_dir) {
        Ok(Some((Some(id), _))) => Ok(id),
        Ok(_) => renew(config_dir),
        Err(Error::Io(e)) => Err(e.into()),
        Err(_) => {
            let id = new_id();
            write(config_dir, &id, Vec::new())?;
            Ok(id)
        }
    }
}

/// Neue Gerätekennung (UUID v7), noch nicht gespeichert.
pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// Erzeugt eine neue Gerätekennung und schreibt sie nach `device.json` (ersetzt die bisherige).
///
/// Gebraucht, wenn die Bibliothek einen Stand bekommt, den dieses Gerät so nie hatte
/// (Sicherung zurückgespielt, Beitritt; Entscheidung R23): Die anderen Geräte kennen vom
/// bisherigen Protokoll dieses Geräts womöglich mehr als die Bibliothek jetzt. Mit neuer Kennung
/// stoßen neue Einträge nie auf eine `seq`, die anderswo schon vergeben ist; die Einträge der
/// alten Kennung laufen wie die eines fremden Geräts weiter zusammen. Die bisherige Kennung steht
/// danach in [`former_ids`].
pub fn renew(config_dir: &Path) -> Result<String> {
    let id = new_id();
    save(config_dir, &id)?;
    Ok(id)
}

/// Eine neue Kennung, bevor eine Bibliothek mit womöglich älterem Stand an die Stelle der offenen
/// tritt (R23).
pub(crate) struct Renewed {
    pub(crate) id: String,
    /// Die Kennung davor, falls bekannt.
    pub(crate) previous: Option<String>,
}

impl Renewed {
    /// Speichert eine neue Kennung. `running` ist die, mit der die offene Bibliothek läuft (`""`,
    /// wenn `device.json` beim Start nicht zu lesen war). Danach kann keine alte wiederkommen:
    /// Lässt sich die Datei ohne bekannte Kennung noch immer nicht lesen, wird sie ersetzt, und
    /// geht auch das nicht, gibt es einen Fehler. `None`: Es gibt keine Datei, und es lässt sich
    /// keine anlegen; dann bleibt das Gerät ohne Kennung.
    pub(crate) fn save(config_dir: &Path, running: &str) -> Result<Option<Renewed>> {
        let known = Some(running.to_string()).filter(|id| !id.is_empty());
        let current = match read(config_dir) {
            Ok(file) => file.and_then(|(id, _)| id),
            Err(e) if known.is_some() => return Err(e),
            Err(_) => {
                let id = new_id();
                write(config_dir, &id, Vec::new())?;
                return Ok(Some(Renewed { id, previous: None }));
            }
        };
        let previous = known.or(current);
        match renew(config_dir) {
            Ok(id) => Ok(Some(Renewed { id, previous })),
            Err(_) if previous.is_none() => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Die Bibliothek ist nicht ersetzt worden: Die Kennung davor gilt weiter. Gelingt das nicht,
    /// gilt ab dem nächsten Start die neue; es geht nichts verloren, aber die Gegenstellen weisen
    /// das Gerät ab, bis es neu gekoppelt ist.
    pub(crate) fn undo(&self, config_dir: &Path) {
        if let Some(previous) = &self.previous {
            if let Err(e) = take_back(config_dir, previous) {
                eprintln!("Bisherige Gerätekennung nicht zurückgeschrieben: {e}");
            }
        }
    }
}

/// Woher die Bibliothek kommt, die [`open_instead`] öffnet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Eine Bibliothek, die es schon gab.
    Existing,
    /// Gerade aus einer Sicherung angelegt ([`library::create_from_backup`]).
    Backup,
}

/// Öffnet die Bibliothek in `db_dir` anstelle von `open` (wie [`open_library_store`]). Ist sie
/// womöglich ein älterer Stand von `open`, bekommt das Gerät vorher eine neue Kennung (R23), wie
/// beim Zurückspielen, und sie verlässt den Verbund: immer, wenn sie aus einer Sicherung stammt,
/// sonst, wenn sie eine Kopie derselben Bibliothek ist, die von diesem Gerät weniger kennt (etwa
/// der alte Ordner nach einem Umzug). Scheitert das Öffnen, gilt die bisherige Kennung weiter.
///
/// Nicht erkannt wird eine ältere Kopie, wenn dazwischen eine andere Bibliothek offen war; dann
/// pausiert erst der Abgleich („hinter seinem eigenen Stand“).
pub fn open_instead(
    open: &Store,
    db_dir: &Path,
    origin: Origin,
    backups_dir: &Path,
    config_dir: &Path,
    now: i64,
) -> Result<(Store, Vec<String>)> {
    let behind = origin == Origin::Backup || is_older_copy(open, &db_dir.join(library::DB_FILE))?;
    if !behind {
        return open_library_store(db_dir, backups_dir, config_dir, now);
    }
    let renewed = Renewed::save(config_dir, open.device_id()).map_err(|e| {
        Error::Invalid(tr!(
            "Die neue Gerätekennung ließ sich nicht speichern, die Bibliothek wurde nicht geöffnet: {e}",
            "The new device ID could not be saved, the library was not opened: {e}"
        ))
    })?;
    let opened = (|| {
        let (mut store, warnings) = open_library_store(db_dir, backups_dir, config_dir, now)?;
        store.leave_sync()?;
        Ok((store, warnings))
    })();
    if let (Err(_), Some(renewed)) = (&opened, &renewed) {
        renewed.undo(config_dir);
    }
    opened
}

/// Ist die Datenbank `db` eine Kopie der Bibliothek `open`, die von diesem Gerät weniger kennt? Ohne
/// Gerätekennung zählt jedes Gerät: Welches dieses hier ist, steht dann nicht fest.
fn is_older_copy(open: &Store, db: &Path) -> Result<bool> {
    let library_id = open.library_id()?;
    if library_id.is_none() || crate::backup::library_id_of(db) != library_id {
        return Ok(false);
    }
    // Hat sie noch kein Protokoll (älteres Schema) oder ist es nicht zu lesen, kennt sie nichts.
    let conn = rusqlite::Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let theirs = vector_of(&conn).unwrap_or_default();
    let running = open.device_id();
    Ok(open.version_vector()?.iter().any(|(device, seq)| {
        (running.is_empty() || device == running) && theirs.get(device).copied().unwrap_or(0) < *seq
    }))
}

/// Frühere Kennungen dieses Geräts, älteste zuerst (höchstens 10). Leer, wenn es keine gibt oder
/// `device.json` nicht lesbar ist.
pub fn former_ids(config_dir: &Path) -> Vec<String> {
    let file = read(config_dir).ok().flatten();
    file.map(|(_, former)| former).unwrap_or_default()
}

/// Macht `device_id` zur Kennung dieses Geräts (atomar in `device.json`, der Konfigurationsordner
/// wird bei Bedarf angelegt) und merkt sich die bisherige als frühere. Eine frühere Kennung wird
/// nie wieder zur aktuellen: Dann gibt es einen Fehler, und nichts ändert sich. Ebenso, wenn
/// `device.json` da, aber nicht zu lesen ist: Sonst gingen die früheren Kennungen verloren.
pub fn save(config_dir: &Path, device_id: &str) -> Result<()> {
    let (current, mut former) = read(config_dir)?.unwrap_or_default();
    if former.iter().any(|f| f == device_id) {
        return Err(reused(device_id));
    }
    former.extend(current.filter(|c| c != device_id));
    write(config_dir, device_id, former)
}

/// Nimmt einen Wechsel der Kennung zurück, dem die Bibliothek nicht gefolgt ist: `device_id` (die
/// Kennung davor) gilt weiter. Die aufgegebene zählt als frühere, denn unter ihr kann schon eine
/// Sicherung liegen. Geht nur für den letzten Wechsel; eine ältere Kennung kommt nie zurück.
/// Lässt sich `device.json` nicht lesen, bleibt sie, und es gibt einen Fehler.
pub fn take_back(config_dir: &Path, device_id: &str) -> Result<()> {
    let (given_up, mut former) = read(config_dir)?.unwrap_or_default();
    if former.last().is_some_and(|f| f == device_id) {
        former.pop();
    }
    if former.iter().any(|f| f == device_id) {
        return Err(reused(device_id));
    }
    former.extend(given_up.filter(|g| g != device_id));
    write(config_dir, device_id, former)
}

fn reused(device_id: &str) -> Error {
    Error::Invalid(tr!(
        "Die Gerätekennung {device_id} wurde schon ersetzt",
        "The device ID {device_id} has already been replaced"
    ))
}

fn write(config_dir: &Path, device_id: &str, mut former_ids: Vec<String>) -> Result<()> {
    let surplus = former_ids.len().saturating_sub(MAX_FORMER);
    former_ids.drain(..surplus);
    std::fs::create_dir_all(config_dir)?;
    let file = DeviceFile {
        device_id: device_id.to_string(),
        former_ids,
    };
    // Temporärdatei und Umbenennen, wie bei `location.json`: ein Absturz lässt keine halbe Datei zurück.
    let tmp = config_dir.join(format!("{DEVICE_FILE}.tmp"));
    std::fs::write(&tmp, serde_json::to_vec_pretty(&file)?)?;
    std::fs::rename(&tmp, config_dir.join(DEVICE_FILE))?;
    Ok(())
}

/// Öffnet die Bibliothek in `db_dir` (mit Backups, siehe `Store::open_with_backups`) und ordnet
/// sie der Gerätekennung aus `config_dir` zu. Lässt sich `device.json` weder lesen noch anlegen,
/// bleibt der Store ohne Gerät (`device_id() == ""`); der Fehler wird nur protokolliert, in Etappe 1
/// ist er für Nutzer folgenlos und gehört nicht in die sichtbaren Warnungen.
pub fn open_library_store(
    db_dir: &Path,
    backups_dir: &Path,
    config_dir: &Path,
    now: i64,
) -> Result<(Store, Vec<String>)> {
    // Vor dem Öffnen: Schon die Sicherungen dabei tragen das Kürzel des Geräts.
    let device = match load_or_create(config_dir) {
        Ok(id) => Some((id, former_ids(config_dir))),
        Err(e) => {
            eprintln!(
                "weile: Gerätekennung nicht verfügbar, die Bibliothek bleibt ohne Gerät: {e}"
            );
            None
        }
    };
    Store::open_with_backups_as(&db_dir.join(library::DB_FILE), backups_dir, now, device)
}

/// Aktuelle (`None`, wenn sie keine UUID ist) und frühere Kennungen aus `device.json`; `None` nur,
/// wenn es die Datei nicht gibt. `Error::Io`: nicht lesbar; andere Fehler: unbrauchbarer Inhalt.
fn read(config_dir: &Path) -> Result<Option<(Option<String>, Vec<String>)>> {
    let bytes = match std::fs::read(config_dir.join(DEVICE_FILE)) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let mut file: DeviceFile = serde_json::from_slice(&bytes)?;
    let valid = |id: &String| uuid::Uuid::parse_str(id).is_ok();
    file.former_ids.retain(valid);
    Ok(Some((Some(file.device_id).filter(valid), file.former_ids)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("weile-device-test-{}", uuid::Uuid::now_v7()))
    }

    #[test]
    fn creates_and_reuses_device_id() {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();

        let first = load_or_create(&dir).unwrap();
        assert_eq!(first.len(), 36, "Kennung ist eine UUID");
        assert!(dir.join(DEVICE_FILE).is_file());

        let second = load_or_create(&dir).unwrap();
        assert_eq!(first, second);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn renew_replaces_device_id() {
        let dir = temp_dir();
        let first = load_or_create(&dir).unwrap();
        let second = renew(&dir).unwrap();
        assert_ne!(first, second);
        assert_eq!(second.len(), 36);
        assert_eq!(load_or_create(&dir).unwrap(), second);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn device_json_without_former_ids_loads() {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let id = new_id();
        let old = serde_json::json!({ "deviceId": id }).to_string();
        std::fs::write(dir.join(DEVICE_FILE), old).unwrap();
        assert_eq!(load_or_create(&dir).unwrap(), id);
        assert_eq!(former_ids(&dir), Vec::<String>::new());
        renew(&dir).unwrap();
        assert_eq!(former_ids(&dir), [id]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn former_ids_are_kept_and_never_come_back() {
        let dir = temp_dir();
        assert!(former_ids(&dir).is_empty());
        let mut ids = vec![load_or_create(&dir).unwrap()];
        for _ in 0..12 {
            ids.push(renew(&dir).unwrap());
        }
        let current = ids.pop().unwrap();
        // Die jüngsten zehn, älteste zuerst.
        assert_eq!(former_ids(&dir), ids[2..]);
        // Die aktuelle erneut zu speichern ändert nichts.
        save(&dir, &current).unwrap();
        assert_eq!(former_ids(&dir), ids[2..]);
        for id in [&ids[2], &ids[11]] {
            assert!(save(&dir, id).is_err());
        }
        assert!(take_back(&dir, &ids[2]).is_err());
        assert_eq!(load_or_create(&dir).unwrap(), current);
        assert_eq!(former_ids(&dir), ids[2..]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Der Wechsel ist gescheitert: Die alte Kennung gilt weiter, die neue war nur ein Versuch.
    #[test]
    fn failed_change_is_taken_back() {
        let dir = temp_dir();
        let old = load_or_create(&dir).unwrap();
        let tried = renew(&dir).unwrap();
        take_back(&dir, &old).unwrap();
        assert_eq!(load_or_create(&dir).unwrap(), old);
        assert_eq!(former_ids(&dir), [tried.as_str()]);
        assert!(save(&dir, &tried).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Ist `device.json` da, aber gerade nicht lesbar, darf niemand sie überschreiben: Die früheren
    /// Kennungen wären verloren. (Ein Verweis auf einen Ordner lässt sich ersetzen, aber nicht
    /// lesen, auch nicht als root.)
    #[cfg(unix)]
    #[test]
    fn unreadable_file_is_not_overwritten() {
        let dir = temp_dir();
        std::fs::create_dir_all(dir.join("ordner")).unwrap();
        let file = dir.join(DEVICE_FILE);
        std::os::unix::fs::symlink(dir.join("ordner"), &file).unwrap();
        assert!(save(&dir, &new_id()).is_err());
        assert!(take_back(&dir, &new_id()).is_err());
        assert!(renew(&dir).is_err());
        assert!(load_or_create(&dir).is_err());
        assert!(file.is_symlink(), "überschrieben");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Unbrauchbarer Inhalt ist kein leerer: Nur beim Start entsteht daraus eine neue Kennung.
    #[test]
    fn broken_file_is_not_replaced_by_a_change() {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(DEVICE_FILE), "das ist Müll {").unwrap();
        assert!(save(&dir, &new_id()).is_err());
        assert!(take_back(&dir, &new_id()).is_err());
        let text = std::fs::read_to_string(dir.join(DEVICE_FILE)).unwrap();
        assert_eq!(text, "das ist Müll {");
        // Ist nur die aktuelle Kennung unbrauchbar, bleiben die früheren auch beim Start.
        let former = new_id();
        let half = serde_json::json!({ "deviceId": "x", "formerIds": [former] }).to_string();
        std::fs::write(dir.join(DEVICE_FILE), half).unwrap();
        let id = load_or_create(&dir).unwrap();
        assert_eq!(former_ids(&dir), [former]);
        assert_eq!(load_or_create(&dir).unwrap(), id);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn creates_missing_config_dir() {
        let dir = temp_dir();
        assert!(!dir.exists());

        let id = load_or_create(&dir).unwrap();
        assert_eq!(id.len(), 36);
        assert!(dir.join(DEVICE_FILE).is_file());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn broken_file_is_replaced() {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(DEVICE_FILE), "das ist Müll {").unwrap();

        let id = load_or_create(&dir).unwrap();
        assert_eq!(id.len(), 36);

        // Danach ist die Datei gültig und liefert dieselbe Kennung.
        let text = std::fs::read_to_string(dir.join(DEVICE_FILE)).unwrap();
        let file: DeviceFile = serde_json::from_str(&text).unwrap();
        assert_eq!(file.device_id, id);
        assert_eq!(load_or_create(&dir).unwrap(), id);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn open_assigns_device_from_config_dir() {
        let root = temp_dir();
        let (db, cfg) = (root.join("lib"), root.join("cfg"));
        std::fs::create_dir_all(&db).unwrap();

        let (store, warnings) =
            open_library_store(&db, &db.join("backups"), &cfg, 1_000_000).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        let text = std::fs::read_to_string(cfg.join(DEVICE_FILE)).unwrap();
        let file: DeviceFile = serde_json::from_str(&text).unwrap();
        assert_eq!(store.device_id(), file.device_id);
        let first = store.device_id().to_string();
        drop(store);

        let (again, _) = open_library_store(&db, &db.join("backups"), &cfg, 1_000_001).unwrap();
        assert_eq!(again.device_id(), first);
        drop(again);

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn unusable_config_dir_leaves_store_without_device() {
        let root = temp_dir();
        let db = root.join("lib");
        std::fs::create_dir_all(&db).unwrap();
        // Der Konfigurationsordner ist in Wirklichkeit eine Datei.
        let cfg = root.join("cfg");
        std::fs::write(&cfg, "keine Ordner").unwrap();

        let (store, warnings) =
            open_library_store(&db, &db.join("backups"), &cfg, 1_000_000).unwrap();
        assert_eq!(store.device_id(), "");
        assert!(warnings.is_empty(), "{warnings:?}");
        drop(store);

        std::fs::remove_dir_all(&root).unwrap();
    }
}
