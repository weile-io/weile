//! Gerätekennung: unter ihr stehen die Einträge dieser Installation im Änderungsprotokoll,
//! eindeutig über (Kennung, `seq`). Deshalb gilt sie je Bibliothek: Schreiben zwei
//! auseinandergelaufene Stände unter derselben, kommen Änderungen still nie an (R12, R23).
//!
//! Zwei Stellen entscheiden zusammen, welche Kennung eine Bibliothek beim Öffnen bekommt:
//! - `device.json` im Konfigurationsordner der App merkt sich je Bibliothek die Kennungen dieser
//!   Installation, jede mit der höchsten eigenen `seq`, die sie je gesehen hat (Höchststand).
//! - Die Bibliothek merkt sich in der Einstellung [`LAST_DEVICE_SETTING`], unter welcher Kennung
//!   sie zuletzt lief. Der Merkwert wandert mit jeder Kopie der Datei.
//!
//! Die gemerkte Kennung bleibt nur, wenn `device.json` sie für diese Bibliothek führt und die
//! Bibliothek nicht hinter dem Höchststand liegt. Sonst (ältere Kopie, Kopie von einem anderen
//! Rechner, aus einer Sicherung angelegt) gibt es eine neue, und die Bibliothek verlässt den
//! Verbund: Ihre Gegenstellen kennen eine andere. Andere Kennungen aus der Liste kommen nie in
//! Frage. Zurückspielen und Beitreten geben immer eine neue, ebenso [`renew`] (neuer Schlüssel für
//! den Abgleich).
//!
//! Den Höchststand schreibt [`record`] beim Öffnen, vor jedem Wechsel, beim Beenden und mit der
//! täglichen Sicherung, nicht bei jeder Änderung. Nach einem Absturz kann er zurückliegen; dann
//! fällt eine ältere Kopie erst in der Sitzung auf („hinter seinem eigenen Stand“).

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::log::vector_of;
use super::stamp::Stamper;
use crate::{library, tr, Error, Result, Store};

pub const DEVICE_FILE: &str = "device.json";
/// Einstellung der Bibliothek: Kennung, unter der sie zuletzt lief. Leer: Sie braucht auf jeden
/// Fall eine neue. Geht in keinen Schnappschuss für andere Geräte.
pub const LAST_DEVICE_SETTING: &str = "lastDevice";
/// So viele Kennungen merkt sich `device.json` höchstens je Bibliothek …
const MAX_IDS: usize = 20;
/// … und so viele Bibliotheken.
const MAX_LIBRARIES: usize = 200;
/// So viele Kennungen stehen höchstens in `formerIds`.
const MAX_FORMER: usize = 10;

/// Inhalt von `device.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeviceFile {
    /// Kennung der zuletzt geöffneten Bibliothek. Bis zur Einführung von `libraries` galt sie für
    /// alle; die erste danach geöffnete Bibliothek behält sie.
    device_id: String,
    /// Kennungen, die zu keiner Liste gehören, deren Sicherungen dieses Gerät aber mit aufräumt:
    /// aus der Zeit vor `libraries` und die der Bibliothek, die ein Beitritt ersetzt hat.
    #[serde(default)]
    former_ids: Vec<String>,
    /// `None`: Datei von vor der Einführung.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    libraries: Option<Libraries>,
}

/// Eine Kennung mit ihrem Höchststand.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct UsedId {
    id: String,
    seq: i64,
}

/// Kennungen je `libraryId`, beides nach letzter Benutzung (jüngste am Ende). In der Datei ein
/// Objekt; die Reihenfolge der Schlüssel bleibt erhalten.
#[derive(Debug, Clone, Default, PartialEq)]
struct Libraries(Vec<(String, Vec<UsedId>)>);

impl Serialize for Libraries {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.collect_map(self.0.iter().map(|(k, v)| (k, v)))
    }
}

impl<'de> Deserialize<'de> for Libraries {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Libraries;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("ein Objekt")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Libraries, A::Error> {
                let mut out = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    out.push(entry);
                }
                Ok(Libraries(out))
            }
        }
        d.deserialize_map(V)
    }
}

fn valid(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok()
}

impl DeviceFile {
    fn ids(&self, library: &str) -> &[UsedId] {
        let all = self.libraries.iter().flat_map(|l| &l.0);
        all.into_iter()
            .find(|(l, _)| l == library)
            .map_or(&[], |(_, ids)| ids)
    }

    fn mark(&self, library: &str, id: &str) -> Option<i64> {
        let used = self.ids(library).iter().find(|u| u.id == id);
        used.map(|u| u.seq)
    }

    /// `library` läuft unter `id` und kennt davon `seq`. Der Höchststand sinkt nie.
    fn touch(&mut self, library: &str, id: &str, seq: i64) {
        if self.libraries.is_none() && self.device_id != id {
            self.add_former(&self.device_id.clone());
        }
        self.device_id = id.to_string();
        let all = &mut self.libraries.get_or_insert_default().0;
        let mut ids = match all.iter().position(|(l, _)| l == library) {
            Some(i) => all.remove(i).1,
            None => Vec::new(),
        };
        let old = ids.iter().position(|u| u.id == id).map(|i| ids.remove(i));
        ids.push(UsedId {
            id: id.to_string(),
            seq: old.map_or(0, |u| u.seq).max(seq),
        });
        ids.drain(..ids.len().saturating_sub(MAX_IDS));
        all.push((library.to_string(), ids));
        all.drain(..all.len().saturating_sub(MAX_LIBRARIES));
    }

    fn add_former(&mut self, id: &str) {
        if valid(id) && !self.former_ids.iter().any(|f| f == id) {
            self.former_ids.push(id.to_string());
            let surplus = self.former_ids.len().saturating_sub(MAX_FORMER);
            self.former_ids.drain(..surplus);
        }
    }

    /// Hält den Stand der offenen Bibliothek fest. Läuft sie ohne Gerät, zählt die Kennung, unter
    /// der sie zuletzt lief.
    fn record(&mut self, store: &Store) -> Result<()> {
        let Some(library) = store.library_id()? else {
            return Ok(());
        };
        let vector = store.version_vector()?;
        let seq = |id: &str| vector.get(id).copied().unwrap_or(0);
        let running = store.device_id();
        if !running.is_empty() {
            self.touch(&library, running, seq(running));
            return Ok(());
        }
        let last = last_device(&store.conn)?.unwrap_or_default();
        let all = self.libraries.iter_mut().flat_map(|l| &mut l.0);
        for used in all.filter(|(l, _)| *l == library).flat_map(|(_, u)| u) {
            if used.id == last {
                used.seq = used.seq.max(seq(&last));
            }
        }
        Ok(())
    }
}

/// Neue Gerätekennung (UUID v7), noch nicht gespeichert.
pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// Alle Kennungen dieses Geräts, deren Sicherungen es bei `library` aufräumt. Leer, wenn es keine
/// gibt oder `device.json` nicht lesbar ist.
pub fn known_ids(config_dir: &Path, library: &str) -> Vec<String> {
    let file = read(config_dir).ok().flatten().unwrap_or_default();
    let ids = file.ids(library).iter().map(|u| u.id.clone());
    file.former_ids.iter().cloned().chain(ids).collect()
}

/// Schreibt den Höchststand der offenen Bibliothek nach `device.json`, falls sich dort etwas
/// ändert. Aufzurufen, bevor eine andere Bibliothek an ihre Stelle tritt, beim Beenden und mit der
/// täglichen Sicherung. Eine nicht lesbare Datei bleibt, wie sie ist (Fehler).
pub fn record(config_dir: &Path, store: &Store) -> Result<()> {
    let before = read(config_dir)?;
    let mut file = before.clone().unwrap_or_default();
    file.record(store)?;
    if before.unwrap_or_default() == file {
        return Ok(());
    }
    write(config_dir, &file)
}

/// Merkt `id` als neue Kennung für `library` vor, die gleich an die Stelle von `open` tritt
/// (Zurückspielen, Beitritt), und hält vorher den Höchststand von `open` fest, beides in einem
/// Schritt. Scheitert das Ersetzen danach, läuft `open` unter ihrer Kennung weiter; die neue bleibt
/// ungenutzt in der Liste.
///
/// Kennt `open` ihr Gerät nicht, weil `device.json` beim Start nicht zu lesen war, und ist sie es
/// noch immer nicht, wird die Datei ersetzt. `false`: Es gibt keine Datei, und es lässt sich keine
/// anlegen; dann bleibt das Gerät ohne Kennung. Sonst ist jeder Fehler einer: nicht ersetzen.
pub fn assign_new(config_dir: &Path, open: &Store, library: &str, id: &str) -> Result<bool> {
    let running = !open.device_id().is_empty();
    let (mut file, exists) = match read(config_dir) {
        Ok(Some(file)) => (file, true),
        Ok(None) => (DeviceFile::default(), false),
        Err(e) if running => return Err(e),
        Err(_) => (DeviceFile::default(), true),
    };
    file.record(open)?;
    if open.library_id()?.as_deref() != Some(library) {
        file.add_former(open.device_id());
    }
    file.touch(library, id, 0);
    match write(config_dir, &file) {
        Ok(()) => Ok(true),
        Err(_) if !exists && !running => Ok(false),
        Err(e) => Err(e),
    }
}

/// Gibt der offenen Bibliothek die Kennung `id` ([`new_id`]) und vergisst alle Gegenstellen: Sie ist
/// danach für jeden Verbund ein neues Gerät; der Inhalt bleibt. Entweder ganz oder gar nicht: Ein
/// Fehler und ein Absturz vor dem Schreiben in die Bibliothek lassen Kennung und Gegenstellen, wie sie
/// waren (in `device.json` steht dann höchstens eine ungenutzte Kennung mehr).
pub fn renew(config_dir: &Path, store: &mut Store, id: &str) -> Result<()> {
    let library = store.library_id()?.unwrap_or_default();
    if library.is_empty() || store.device_id().is_empty() || !valid(id) {
        return Err(Error::Invalid(tr!(
            "Ohne Gerätekennung und Bibliothekskennung gibt es keine neue",
            "There is no new device ID without a device ID and a library ID"
        )));
    }
    // Alles, was scheitern kann, vor dem Schreiben in die Bibliothek.
    let stamper = Stamper::load(&store.conn, id)?;
    assign_new(config_dir, store, &library, id)?;
    if let Err(e) = begin(&store.conn, id) {
        // Die bisherige ist wieder die zuletzt benutzte.
        let _ = record(config_dir, store);
        return Err(e);
    }
    store.stamper = stamper;
    store.former_devices = known_ids(config_dir, &library);
    Ok(())
}

/// Öffnet die Bibliothek in `db_dir` (mit Backups, siehe `Store::open_with_backups`) unter ihrer
/// Gerätekennung (siehe Moduldoku). Der einzige Ort, der sie beim Öffnen bestimmt. Lässt sich
/// `device.json` nicht lesen oder eine neue Kennung nicht speichern, bleibt der Store ohne Gerät
/// (`device_id() == ""`); der Fehler wird nur protokolliert.
///
/// Ist noch eine andere Bibliothek offen, vorher [`record`] für sie aufrufen: Die neue kann eine
/// ältere Kopie davon sein.
pub fn open_library_store(
    db_dir: &Path,
    backups_dir: &Path,
    config_dir: &Path,
    now: i64,
) -> Result<(Store, Vec<String>)> {
    let db = db_dir.join(library::DB_FILE);
    Store::open_with_backups_as(&db, backups_dir, now, Some(config_dir))
}

/// Wie [`open_library_store`] für eine gerade aus einer Sicherung angelegte Bibliothek
/// ([`library::create_from_backup`]), aber ein Fehler, wenn sich ihre neue Kennung nicht speichern
/// lässt.
pub fn open_created_store(
    db_dir: &Path,
    backups_dir: &Path,
    config_dir: &Path,
    now: i64,
) -> Result<(Store, Vec<String>)> {
    let (store, warnings) = open_library_store(db_dir, backups_dir, config_dir, now)?;
    if store.device_id().is_empty() {
        return Err(Error::Invalid(tr!(
            "Die neue Gerätekennung ließ sich nicht speichern, die Bibliothek wurde nicht geöffnet",
            "The new device ID could not be saved, the library was not opened"
        )));
    }
    Ok((store, warnings))
}

/// Kennung für eine Bibliothek, die gerade geöffnet wird.
pub(crate) struct Choice {
    pub(crate) id: String,
    /// `libraryId`; neu, wenn die Bibliothek noch keine hat.
    library: String,
    file: DeviceFile,
    /// Die Bibliothek behält ihre Kennung und damit ihre Gegenstellen.
    keep: bool,
}

impl Choice {
    /// Bestimmt die Kennung, ohne etwas zu ändern; `conn` darf noch ein älteres Schema haben.
    /// `None`: `device.json` ist nicht zu lesen.
    pub(crate) fn new(config_dir: &Path, conn: &Connection) -> Result<Option<Choice>> {
        let file = match read(config_dir) {
            Ok(file) => file.unwrap_or_default(),
            Err(Error::Io(e)) => {
                unavailable(&e.into());
                return Ok(None);
            }
            // Unbrauchbarer Inhalt: Es entsteht eine neue Datei.
            Err(_) => DeviceFile::default(),
        };
        let (mut library, mut last, mut vector) = (None, None, BTreeMap::new());
        if has_table(conn, "settings")? {
            library = text_setting(conn, crate::LIBRARY_ID_SETTING)?.filter(|l| !l.is_empty());
            last = last_device(conn)?;
        }
        if has_table(conn, "sync_seq")? {
            vector = vector_of(conn)?;
        }
        let library = library.unwrap_or_else(|| uuid::Uuid::now_v7().to_string());
        let known = if file.libraries.is_none() && valid(&file.device_id) {
            // Datei von vor der Einführung: Die erste Bibliothek behält die bisherige Kennung,
            // außer sie lief zuletzt unter einer anderen oder braucht eine neue.
            let current = &file.device_id;
            last.is_none_or(|l| l == *current).then(|| current.clone())
        } else {
            last.filter(|id| {
                let seq = vector.get(id).copied().unwrap_or(0);
                file.mark(&library, id).is_some_and(|mark| seq >= mark)
            })
        };
        Ok(Some(Choice {
            keep: known.is_some(),
            id: known.unwrap_or_else(new_id),
            library,
            file,
        }))
    }

    /// Ordnet die geöffnete, migrierte Bibliothek der Kennung zu. Was zuerst geschrieben wird,
    /// entscheidet, was ein Absturz dazwischen anrichtet:
    /// - Die Kennung bleibt (auch bei der Übernahme aus einer Datei von vor der Einführung): erst
    ///   die Bibliothek, dann `device.json`. Umgekehrt wäre die Datei schon auf dem neuen Stand und
    ///   die Bibliothek ohne Merkwert; sie bekäme beim nächsten Öffnen eine neue.
    /// - Eine neue: erst `device.json`, dann die Bibliothek. Die Liste führt dann eine Kennung, die
    ///   niemand benutzt hat, und das nächste Öffnen nimmt wieder eine neue.
    pub(crate) fn apply(mut self, config_dir: &Path, store: &mut Store) -> Result<()> {
        if store.library_id()?.is_none() {
            let id = serde_json::Value::String(self.library.clone());
            store.set_setting(crate::LIBRARY_ID_SETTING, &id)?;
        }
        if self.keep {
            set_last_device(&store.conn, &self.id)?;
        }
        if self.file.mark(&self.library, &self.id).is_none() {
            self.file.touch(&self.library, &self.id, 0);
            if let Err(e) = write(config_dir, &self.file) {
                unavailable(&e);
                return Ok(());
            }
        }
        if !self.keep {
            begin(&store.conn, &self.id)?;
        }
        store.set_device(&self.id)?;
        store.former_devices = known_ids(config_dir, &self.library);
        if let Err(e) = record(config_dir, store) {
            eprintln!("weile: Stand der Gerätekennung nicht gespeichert: {e}");
        }
        Ok(())
    }
}

fn unavailable(e: &Error) {
    eprintln!("weile: Gerätekennung nicht verfügbar, die Bibliothek bleibt ohne Gerät: {e}");
}

/// Ab jetzt läuft die Bibliothek unter der neuen Kennung `id` (leer: Sie bekommt beim nächsten
/// Öffnen eine) und ist in keinem Verbund mehr, beides in einem Schritt. Geht auch vor der
/// Migration.
pub(crate) fn begin(conn: &Connection, id: &str) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    set_last_device(&tx, id)?;
    for table in ["sync_peers", "sync_unservable"] {
        if has_table(&tx, table)? {
            tx.execute(&format!("DELETE FROM {table}"), [])?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// Merkt in der Bibliothek, unter welcher Kennung sie läuft.
pub(crate) fn set_last_device(conn: &Connection, id: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2) \
         ON CONFLICT(key) DO UPDATE SET value = excluded.value WHERE value <> excluded.value",
        rusqlite::params![LAST_DEVICE_SETTING, serde_json::to_string(id)?],
    )?;
    Ok(())
}

/// Kennung, unter der die Bibliothek zuletzt lief; `None`, wenn sie noch nie eine gemerkt hat.
fn last_device(conn: &Connection) -> Result<Option<String>> {
    text_setting(conn, LAST_DEVICE_SETTING)
}

/// Einstellung als Text; ein unbrauchbarer Wert zählt als leer.
fn text_setting(conn: &Connection, key: &str) -> Result<Option<String>> {
    let raw: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(raw.map(|v| serde_json::from_str(&v).unwrap_or_default()))
}

fn has_table(conn: &Connection, name: &str) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        [name],
        |r| r.get(0),
    )?)
}

fn write(config_dir: &Path, file: &DeviceFile) -> Result<()> {
    std::fs::create_dir_all(config_dir)?;
    // Temporärdatei und Umbenennen, wie bei `location.json`: ein Absturz lässt keine halbe Datei zurück.
    let tmp = config_dir.join(format!("{DEVICE_FILE}.tmp"));
    // Erst auf den Datenträger, dann umbenennen: Sonst kann nach einem Stromausfall der neue Name
    // auf eine leere Datei zeigen, und jede Bibliothek bekäme eine neue Kennung.
    let mut out = std::fs::File::create(&tmp)?;
    out.write_all(&serde_json::to_vec_pretty(file)?)?;
    out.sync_all()?;
    drop(out);
    std::fs::rename(&tmp, config_dir.join(DEVICE_FILE))?;
    Ok(())
}

/// Inhalt von `device.json` ohne unbrauchbare Kennungen; `None` nur, wenn es die Datei nicht gibt.
/// `Error::Io`: nicht lesbar; andere Fehler: unbrauchbarer Inhalt.
fn read(config_dir: &Path) -> Result<Option<DeviceFile>> {
    let bytes = match std::fs::read(config_dir.join(DEVICE_FILE)) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let mut file: DeviceFile = serde_json::from_slice(&bytes)?;
    file.former_ids.retain(|id| valid(id));
    for (_, ids) in file.libraries.iter_mut().flat_map(|l| &mut l.0) {
        ids.retain(|u| valid(&u.id));
    }
    Ok(Some(file))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("weile-device-test-{}", uuid::Uuid::now_v7()))
    }

    /// Öffnet die Bibliothek `name` unter `root`.
    fn open(root: &Path, name: &str) -> Store {
        let db = root.join(name);
        std::fs::create_dir_all(&db).unwrap();
        let opened = open_library_store(&db, &db.join("backups"), &root.join("cfg"), 1_000_000);
        let (store, warnings) = opened.unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        store
    }

    fn write_raw(root: &Path, text: &str) {
        std::fs::create_dir_all(root.join("cfg")).unwrap();
        std::fs::write(root.join("cfg").join(DEVICE_FILE), text).unwrap();
    }

    #[test]
    fn each_library_has_its_own_id_and_keeps_it() {
        let root = temp_dir();
        let x = open(&root, "x");
        let (id, library) = (x.device_id().to_string(), x.library_id().unwrap().unwrap());
        assert!(valid(&id));
        drop(x);
        assert_ne!(open(&root, "y").device_id(), id);
        // Auch ohne eigenen Eintrag: Die Kennung kann schon gekoppelt sein.
        let x = open(&root, "x");
        assert_eq!(x.device_id(), id);
        assert_eq!(known_ids(&root.join("cfg"), &library), [id.as_str()]);
        // So steht es in der Datei.
        let text = std::fs::read_to_string(root.join("cfg").join(DEVICE_FILE)).unwrap();
        let file: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(file["deviceId"], *id);
        assert_eq!(
            file["libraries"][&library],
            serde_json::json!([{ "id": id, "seq": 0 }])
        );
        drop(x);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Datei von vor der Einführung: Die erste Bibliothek behält die Kennung, jede weitere bekommt
    /// eine eigene. Die früheren Kennungen bleiben zum Aufräumen.
    #[test]
    fn old_file_hands_its_id_to_the_first_library() {
        for former in [None, Some(new_id())] {
            let root = temp_dir();
            let id = new_id();
            let mut old = serde_json::json!({ "deviceId": id });
            if let Some(f) = &former {
                old["formerIds"] = serde_json::json!([f]);
            }
            write_raw(&root, &old.to_string());
            for _ in 0..2 {
                let x = open(&root, "x");
                assert_eq!(x.device_id(), id);
                assert_eq!(
                    x.device_tags().len(),
                    1 + usize::from(former.is_some()),
                    "{former:?}"
                );
                assert_ne!(open(&root, "y").device_id(), id);
            }
            std::fs::remove_dir_all(&root).unwrap();
        }
    }

    /// Ist `device.json` da, aber gerade nicht lesbar, darf niemand sie überschreiben. (Ein Verweis
    /// auf einen Ordner lässt sich ersetzen, aber nicht lesen, auch nicht als root.)
    #[cfg(unix)]
    #[test]
    fn unreadable_file_is_not_overwritten() {
        let root = temp_dir();
        let x = open(&root, "x");
        let id = x.device_id().to_string();
        let file = root.join("cfg").join(DEVICE_FILE);
        std::fs::rename(&file, root.join("weg")).unwrap();
        std::os::unix::fs::symlink(&root, &file).unwrap();
        assert!(record(&root.join("cfg"), &x).is_err());
        assert!(assign_new(&root.join("cfg"), &x, "l", &new_id()).is_err());
        drop(x);
        assert_eq!(open(&root, "x").device_id(), "");
        assert!(file.is_symlink(), "überschrieben");
        // Wieder lesbar: Es geht unter der bisherigen weiter.
        std::fs::remove_file(&file).unwrap();
        std::fs::rename(root.join("weg"), &file).unwrap();
        assert_eq!(open(&root, "x").device_id(), id);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Unbrauchbarer Inhalt: Beim Öffnen entsteht eine neue Datei, sonst bleibt er stehen.
    #[test]
    fn broken_file_is_replaced_only_on_open() {
        let root = temp_dir();
        let x = open(&root, "x");
        let id = x.device_id().to_string();
        write_raw(&root, "das ist Müll {");
        assert!(record(&root.join("cfg"), &x).is_err());
        assert!(assign_new(&root.join("cfg"), &x, "l", &new_id()).is_err());
        let text = std::fs::read_to_string(root.join("cfg").join(DEVICE_FILE)).unwrap();
        assert_eq!(text, "das ist Müll {");
        drop(x);
        let new = open(&root, "x").device_id().to_string();
        assert!(valid(&new) && new != id);
        assert_eq!(open(&root, "x").device_id(), new);
        // Ist nur die aktuelle Kennung unbrauchbar, bleiben die früheren.
        let former = new_id();
        let half = serde_json::json!({ "deviceId": "x", "formerIds": [former] });
        write_raw(&root, &half.to_string());
        let y = open(&root, "y");
        let ids = known_ids(&root.join("cfg"), &y.library_id().unwrap().unwrap());
        assert_eq!(ids, [former, y.device_id().to_string()]);
        drop(y);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn unusable_config_dir_leaves_store_without_device() {
        let root = temp_dir();
        std::fs::create_dir_all(&root).unwrap();
        // Der Konfigurationsordner ist in Wirklichkeit eine Datei.
        std::fs::write(root.join("cfg"), "keine Ordner").unwrap();
        assert_eq!(open(&root, "x").device_id(), "");
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Lässt sich eine neue Kennung nicht speichern, läuft die Bibliothek ohne; eine schon bekannte
    /// bleibt.
    #[test]
    fn unwritable_file_never_gives_an_unsaved_id() {
        let root = temp_dir();
        let id = open(&root, "x").device_id().to_string();
        // Wo die Temporärdatei hin soll, liegt ein Ordner: lesbar, aber nicht zu ersetzen.
        let tmp = root.join("cfg").join(format!("{DEVICE_FILE}.tmp"));
        std::fs::create_dir(&tmp).unwrap();
        assert_eq!(open(&root, "y").device_id(), "");
        assert_eq!(open(&root, "x").device_id(), id);
        let created = root.join("y");
        assert!(open_created_store(&created, &created, &root.join("cfg"), 0).is_err());
        std::fs::remove_dir(&tmp).unwrap();
        assert!(valid(open(&root, "y").device_id()));
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Absturz zwischen den beiden Schreibvorgängen: `device.json` führt die neue Kennung schon, die
    /// Bibliothek noch nicht. Sie bekommt wieder eine neue, keine wird doppelt benutzt.
    #[test]
    fn crash_between_file_and_library_gives_a_new_id_again() {
        let root = temp_dir();
        let x = open(&root, "x");
        let library = x.library_id().unwrap().unwrap();
        begin(&x.conn, "").unwrap();
        drop(x);
        let half_done = new_id();
        let mut file = read(&root.join("cfg")).unwrap().unwrap();
        file.touch(&library, &half_done, 0);
        write(&root.join("cfg"), &file).unwrap();
        let id = open(&root, "x").device_id().to_string();
        assert!(!file.ids(&library).iter().any(|u| u.id == id));
        assert_eq!(open(&root, "x").device_id(), id);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Übernahme der Kennung aus einer Datei von vor der Einführung, Absturz nach dem ersten
    /// Schreibvorgang: Die Bibliothek merkt sich die Kennung zuerst und behält sie beim nächsten
    /// Mal. Stünde zuerst `device.json`, bekäme sie eine neue und verlöre ihre Kopplung.
    #[test]
    fn crash_while_taking_over_the_old_id_keeps_it() {
        let root = temp_dir();
        let id = new_id();
        let old = serde_json::json!({ "deviceId": id }).to_string();
        write_raw(&root, &old);
        // Der Schreibvorgang für `device.json` kommt nicht durch (Ordner statt Temporärdatei).
        let tmp = root.join("cfg").join(format!("{DEVICE_FILE}.tmp"));
        std::fs::create_dir(&tmp).unwrap();
        let x = open(&root, "x");
        let text = std::fs::read_to_string(root.join("cfg").join(DEVICE_FILE)).unwrap();
        assert_eq!(text, old);
        assert_eq!(last_device(&x.conn).unwrap(), Some(id.clone()));
        drop(x);
        std::fs::remove_dir(&tmp).unwrap();
        for _ in 0..2 {
            assert_eq!(open(&root, "x").device_id(), id);
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Neue Kennung für die offene Bibliothek: Gegenstellen weg, Inhalt und Zählung bleiben heil.
    /// Scheitert `device.json` oder stürzt es vor der Bibliothek ab, ist alles beim Alten.
    #[test]
    fn renewed_library_is_a_new_device_or_unchanged() {
        let root = temp_dir();
        let cfg = root.join("cfg");
        let mut x = open(&root, "x");
        let old = x.device_id().to_string();
        x.create_topic(1_000_000, "Europe/Berlin", "Vorher")
            .unwrap();
        let peer = |x: &Store, id: &str, fp: &str| {
            let sql = "INSERT INTO sync_peers (device_id, name, fingerprint, paired_at) \
                       VALUES (?1, 'B', ?2, 1)";
            x.conn.execute(sql, [id, &fp.repeat(64)]).unwrap();
        };
        peer(&x, "dev-b", "b");
        let peers = |x: &Store| x.sync_peers().unwrap().len();

        let tmp = cfg.join(format!("{DEVICE_FILE}.tmp"));
        std::fs::create_dir(&tmp).unwrap();
        assert!(renew(&cfg, &mut x, &new_id()).is_err());
        std::fs::remove_dir(&tmp).unwrap();
        assert_eq!((x.device_id(), peers(&x)), (old.as_str(), 1));

        // Absturz nach `device.json`.
        let library = x.library_id().unwrap().unwrap();
        assert!(assign_new(&cfg, &x, &library, &new_id()).unwrap());
        drop(x);
        let mut x = open(&root, "x");
        assert_eq!((x.device_id(), peers(&x)), (old.as_str(), 1));

        // Die Bibliothek selbst lässt sich nicht schreiben.
        x.conn.execute_batch("PRAGMA query_only = 1").unwrap();
        assert!(renew(&cfg, &mut x, &new_id()).is_err());
        x.conn.execute_batch("PRAGMA query_only = 0").unwrap();
        assert_eq!((x.device_id(), peers(&x)), (old.as_str(), 1));

        let new = new_id();
        renew(&cfg, &mut x, &new).unwrap();
        assert_eq!((x.device_id(), peers(&x)), (new.as_str(), 0));
        let before = x.version_vector().unwrap()[&old];
        x.create_topic(2_000_000, "Europe/Berlin", "Nachher")
            .unwrap();
        let vector = x.version_vector().unwrap();
        assert_eq!(vector[&old], before);
        assert!(vector[&new] > 0);
        drop(x);
        let x = open(&root, "x");
        assert_eq!((x.device_id(), peers(&x)), (new.as_str(), 0));
        assert_eq!(x.document_count().unwrap(), 2);
        drop(x);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn mark_only_rises_and_lists_are_bounded() {
        let mut f = DeviceFile::default();
        f.touch("x", "a", 5);
        f.touch("x", "a", 3);
        assert_eq!(f.mark("x", "a"), Some(5));
        for i in 0..30 {
            f.touch("x", &format!("n{i}"), 0);
            f.touch("x", "a", 0);
        }
        assert_eq!(f.ids("x").len(), MAX_IDS);
        assert_eq!(f.mark("x", "a"), Some(5));
        assert_eq!(f.mark("x", "n10"), None);
        for i in 0..300 {
            f.touch(&format!("l{i}"), "b", 0);
            f.touch("x", "a", 0);
        }
        assert_eq!(f.libraries.as_ref().unwrap().0.len(), MAX_LIBRARIES);
        assert_eq!(f.mark("x", "a"), Some(5));
        assert_eq!(f.mark("l100", "b"), None);
        // Die Reihenfolge übersteht die Datei.
        let text = serde_json::to_string(&f).unwrap();
        assert_eq!(serde_json::from_str::<DeviceFile>(&text).unwrap(), f);
    }
}
