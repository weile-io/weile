//! Geteilte Einstellungen (Spec 5): Was den Inhalt der Bibliothek betrifft, ist auf allen Geräten
//! gleich. Jeder Schlüssel ist eine Zeile in `sync_settings`, protokolliert unter dem Schlüssel
//! selbst; es gilt die mit dem höheren `(hlc, origin_device)`.
//!
//! Listen sind in Einträge zerlegt (ein Schlüssel je Eintrag, Wert `true`): Was zwei Geräte
//! unabhängig ergänzen, bleibt beides. Entfernen schreibt `null`; die Zeile bleibt, sonst käme der
//! Eintrag vom anderen Gerät zurück.
//!
//! Schlüssel, die diese Version nicht kennt, werden gespeichert und weitergegeben.

use std::collections::BTreeMap;

use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde_json::Value;

use super::log::{log_change, ChangeKind};
use super::stamp::Stamper;
use crate::blocks::canonical;
use crate::library::{redacted_setting, DEVICE_SETTINGS};
use crate::{tr, Error, Result, Store, SyncPeer};

/// Eigene E-Mail-Adressen: je Adresse `calendar.myEmails:<adresse>`.
const MY_EMAILS_KEY: &str = "calendar.myEmails";
/// Ausgeblendete Namensvorschläge: `unlinkedHidden:<dokument>:<person>`.
const UNLINKED_HIDDEN_KEY: &str = "unlinkedHidden";
/// Wer Mails abholt: `mailInbox:<gerätekennung>`. Mit Doppelpunkt, denn `mailInbox` allein ist die
/// Geräteeinstellung mit den Zugangsdaten.
const MAIL_DEVICES_KEY: &str = "mailInbox:";

/// So viele Zeichen darf ein Schlüssel haben …
const MAX_KEY: usize = 512;
/// … und so viele Bytes ein Wert.
const MAX_VALUE: usize = 64 * 1024;

/// Prüft Schlüssel und Wert, eigene wie fremde: Was hier durchgeht, nimmt jede Gegenstelle an.
pub(crate) fn check(key: &str, value: &str) -> Result<()> {
    if !(1..=MAX_KEY).contains(&key.chars().count()) {
        return Err(Error::Invalid(tr!(
            "Einstellung: Der Schlüssel muss 1 bis {MAX_KEY} Zeichen haben",
            "Setting: the key must have 1 to {MAX_KEY} characters"
        )));
    }
    if value.len() > MAX_VALUE || serde_json::from_str::<Value>(value).is_err() {
        return Err(Error::Invalid(tr!(
            "Einstellung {}: Der Wert ist kein JSON oder zu groß",
            "Setting {}: the value is not JSON or too large",
            redacted_setting(key)
        )));
    }
    Ok(())
}

fn normalize_email(address: &str) -> String {
    address.trim().to_lowercase()
}

/// Vor der Umstellung auf Schema 19: ersetzt die beiden alten Listen in `settings` durch die Schlüssel, die
/// daraus werden (JSON-Array); die Migration übernimmt sie unverändert. Hier statt in SQL, denn nur so ist
/// jeder Schlüssel genau der, den [`Store::set_my_email`] anspricht (`lower()` in SQLite kennt nur ASCII),
/// und besteht [`check`]. Unlesbares wird übersprungen.
pub(crate) fn prepare_migration(conn: &Connection) -> Result<()> {
    for list in [MY_EMAILS_KEY, UNLINKED_HIDDEN_KEY] {
        let old: Option<Value> = conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [list], |r| {
                Ok(serde_json::from_slice(r.get_ref(0)?.as_bytes().unwrap_or_default()).ok())
            })
            .optional()?
            .flatten();
        let mut keys: Vec<String> = Vec::new();
        match &old {
            Some(Value::Array(all)) if list == MY_EMAILS_KEY => {
                let all = all.iter().filter_map(Value::as_str).map(normalize_email);
                keys.extend(all.filter(|a| !a.is_empty()).map(|a| format!("{list}:{a}")));
            }
            Some(Value::Object(all)) if list == UNLINKED_HIDDEN_KEY => {
                for (document, people) in all {
                    let people = people.as_array().into_iter().flatten();
                    for person in people.filter_map(Value::as_str) {
                        if hidden_ids_ok(document, person) {
                            keys.push(format!("{list}:{document}:{person}"));
                        }
                    }
                }
            }
            _ => {}
        }
        // SQLite schnitte Text am Nullzeichen ab.
        keys.retain(|k| !k.contains('\0') && check(k, "true").is_ok());
        conn.execute(
            "UPDATE settings SET value = ?2 WHERE key = ?1",
            params![list, serde_json::to_string(&keys)?],
        )?;
    }
    Ok(())
}

/// Am ersten Doppelpunkt trennt `unlinked_hidden`.
fn hidden_ids_ok(document: &str, person: &str) -> bool {
    !document.is_empty() && !document.contains(':') && !person.is_empty()
}

/// Gespeicherter Wert als Text, auch `null`.
fn stored(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT value FROM sync_settings WHERE key = ?1",
            [key],
            |r| r.get(0),
        )
        .optional()?)
}

/// Wert einer geteilten Einstellung; `None`, wenn es sie nicht gibt oder sie entfernt ist.
pub(crate) fn read(conn: &Connection, key: &str) -> Result<Option<Value>> {
    let value = stored(conn, key)?
        .map(|v| serde_json::from_str(&v))
        .transpose()?;
    Ok(value.filter(|v: &Value| !v.is_null()))
}

/// Schreibt, wenn der Wert nicht schon gilt.
fn put(tx: &Transaction, stamper: &mut Stamper, key: &str, value: &Value, now: i64) -> Result<()> {
    check(key, &canonical(value))?;
    if read(tx, key)?.as_ref().unwrap_or(&Value::Null) == value {
        return Ok(());
    }
    write(tx, stamper, key, value, now)
}

/// Schreibt auf jeden Fall, mit neuem Stempel und Protokolleintrag.
fn write(
    tx: &Transaction,
    stamper: &mut Stamper,
    key: &str,
    value: &Value,
    now: i64,
) -> Result<()> {
    let text = canonical(value);
    check(key, &text)?;
    let hlc = stamper.next(now);
    let device = stamper.device();
    let rev: i64 = tx.query_row(
        "INSERT INTO sync_settings (key, value, origin_device, hlc, rev)
         VALUES (?1, ?2, ?3, ?4, 1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value,
           origin_device = excluded.origin_device, hlc = excluded.hlc, rev = rev + 1
         RETURNING rev",
        params![key, text, device, hlc],
        |r| r.get(0),
    )?;
    log_change(tx, device, ChangeKind::Setting, key, rev, hlc)
}

fn mail_key(device: &str) -> String {
    format!("{MAIL_DEVICES_KEY}{device}")
}

impl Store {
    pub fn shared_setting(&self, key: &str) -> Result<Option<Value>> {
        read(&self.conn, key)
    }

    /// Setzt eine geteilte Einstellung; `null` entfernt sie. Gilt der Wert schon, wird nichts
    /// geschrieben: Sonst verdrängte er eine Änderung, die noch vom anderen Gerät unterwegs ist.
    pub fn set_shared_setting(&mut self, key: &str, value: &Value, now: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        put(&tx, &mut self.stamper, key, value, now)?;
        tx.commit()?;
        Ok(())
    }

    /// Schlüssel (ohne `prefix`) und Werte aller Einstellungen, die mit `prefix` beginnen, sortiert;
    /// ohne entfernte.
    fn shared_entries(&self, prefix: &str) -> Result<Vec<(String, Value)>> {
        let mut st = self.conn.prepare(
            "SELECT substr(key, length(?1) + 1), value FROM sync_settings
             WHERE substr(key, 1, length(?1)) = ?1 ORDER BY key",
        )?;
        let rows = st.query_map([prefix], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for row in rows {
            let (key, value) = row?;
            let value: Value = serde_json::from_str(&value)?;
            if !value.is_null() {
                out.push((key, value));
            }
        }
        Ok(out)
    }

    /// Einträge einer Liste: die Schlüssel mit dem Wert `true`.
    fn shared_list(&self, prefix: &str) -> Result<Vec<String>> {
        let all = self.shared_entries(prefix)?.into_iter();
        Ok(all
            .filter(|(_, v)| *v == Value::Bool(true))
            .map(|(k, _)| k)
            .collect())
    }

    /// Eigene E-Mail-Adressen, klein geschrieben und sortiert.
    pub fn my_emails(&self) -> Result<Vec<String>> {
        self.shared_list(&format!("{MY_EMAILS_KEY}:"))
    }

    /// Ergänzt oder entfernt eine eigene Adresse; Groß-/Kleinschreibung ist egal.
    pub fn set_my_email(&mut self, address: &str, mine: bool, now: i64) -> Result<()> {
        let address = normalize_email(address);
        if address.is_empty() {
            return Err(Error::Invalid(tr!("Adresse fehlt", "Address missing")));
        }
        let value = if mine { Value::Bool(true) } else { Value::Null };
        let key = format!("{MY_EMAILS_KEY}:{address}");
        self.set_shared_setting(&key, &value, now)
    }

    /// Ausgeblendete Namensvorschläge: Dokument → Personen.
    pub fn unlinked_hidden(&self) -> Result<BTreeMap<String, Vec<String>>> {
        let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for entry in self.shared_list(&format!("{UNLINKED_HIDDEN_KEY}:"))? {
            if let Some((document, person)) = entry.split_once(':') {
                let people = out.entry(document.to_string()).or_default();
                people.push(person.to_string());
            }
        }
        Ok(out)
    }

    /// Blendet den Vorschlag, `person` in `document` zu verknüpfen, aus.
    pub fn hide_unlinked(&mut self, document: &str, person: &str, now: i64) -> Result<()> {
        if !hidden_ids_ok(document, person) {
            return Err(Error::Invalid(tr!(
                "Kennung des Dokuments oder der Person fehlt oder ist ungültig",
                "The document or person ID is missing or invalid"
            )));
        }
        let key = format!("{UNLINKED_HIDDEN_KEY}:{document}:{person}");
        self.set_shared_setting(&key, &Value::Bool(true), now)
    }

    /// Je Gerät (Kennung), ob es den Mail-Eingang abholt.
    pub fn mail_devices(&self) -> Result<BTreeMap<String, bool>> {
        let all = self.shared_entries(MAIL_DEVICES_KEY)?.into_iter();
        Ok(all.filter_map(|(k, v)| Some((k, v.as_bool()?))).collect())
    }

    /// Gekoppelte Geräte, die den Mail-Eingang abholen, wie [`Store::sync_peers`] sortiert. Eigene frühere
    /// Kennungen und entkoppelte Geräte gehören nicht dazu.
    pub fn mail_peers(&self) -> Result<Vec<SyncPeer>> {
        let devices = self.mail_devices()?;
        let mut peers = self.sync_peers()?;
        let own = self.device_id();
        peers.retain(|p| p.device_id != own && devices.get(&p.device_id) == Some(&true));
        Ok(peers)
    }

    /// Welches Gerät zuletzt bestimmt hat, ob dieses hier den Mail-Eingang abholt.
    pub fn mail_set_by(&self) -> Result<Option<String>> {
        let key = mail_key(self.device_id());
        let sql = "SELECT origin_device FROM sync_settings WHERE key = ?1";
        let by = self.conn.query_row(sql, [key], |r| r.get(0));
        Ok(by.optional()?)
    }

    /// Speichert Einstellungen dieses Geräts zusammen mit dem, was die anderen davon wissen: ob es den
    /// Mail-Eingang abholt (`fetch`; `None`: nichts dazu festhalten) und welche es dafür nicht mehr tun
    /// sollen (`turn_off`, nur mit `fetch` = `true`). Alles oder nichts.
    ///
    /// In `turn_off` zählt nur, wer in [`Store::mail_peers`] steht; alles andere wird übergangen. Ohne
    /// Gerätekennung wird nur `settings` gespeichert.
    pub fn save_mail_inbox(
        &mut self,
        settings: &[(&str, Value)],
        fetch: Option<bool>,
        turn_off: &[String],
        now: i64,
    ) -> Result<()> {
        if let Some((key, _)) = settings.iter().find(|(k, _)| !DEVICE_SETTINGS.contains(k)) {
            return Err(Error::Invalid(tr!(
                "Einstellung {key} gehört nicht zu diesem Gerät",
                "Setting {key} does not belong to this device"
            )));
        }
        let own = self.device_id().to_string();
        let fetch = fetch.filter(|_| !own.is_empty());
        let mut off: Vec<String> = Vec::new();
        if fetch == Some(true) && !turn_off.is_empty() {
            let peers = self.mail_peers()?.into_iter().map(|p| p.device_id);
            off.extend(peers.filter(|id| turn_off.contains(id)));
        }
        let tx = self.conn.transaction()?;
        for (key, value) in settings {
            tx.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, canonical(value)],
            )?;
        }
        for id in &off {
            let (key, off) = (mail_key(id), Value::Bool(false));
            put(&tx, &mut self.stamper, &key, &off, now)?;
        }
        if let Some(on) = fetch {
            let (key, on) = (mail_key(&own), Value::Bool(on));
            // Der eigene Eintrag kommt zuletzt und immer neu, wenn andere aufhören sollen: Schalten
            // sich zwei Geräte ohne Verbindung gegenseitig aus, bleibt so das an, auf dem es zuletzt
            // geschah, statt keines.
            if off.is_empty() {
                put(&tx, &mut self.stamper, &key, &on, now)?;
            } else {
                write(&tx, &mut self.stamper, &key, &on, now)?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}
