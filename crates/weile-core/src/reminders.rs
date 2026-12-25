//! Erinnerungen an fällige Aufgaben: welche dieses Gerät schon gezeigt hat.
//!
//! Jedes Gerät erinnert selbst, einmal je Aufgabe und Fälligkeit. Gemerkt wird das in der Einstellung
//! [`SENT_KEY`] der Bibliothek, die kein Abgleich und kein Schnappschuss überträgt. Bis zur Etappe 4 des
//! Abgleichs stand es in `reminders_sent` und wanderte mit (`sync::sets`): Nur eines der Geräte erinnerte. Diese
//! Tabelle bekommt keine neuen Zeilen mehr. Was ältere Fassungen anderer Geräte noch schicken, wird weitergereicht,
//! zählt hier aber nicht; eigene Zeilen (ein älteres Weile lief zwischendurch auf diesem Gerät) zählen.

use rusqlite::{params, Connection};

use crate::sync::settings;
use crate::Result;

/// Gezeigte Erinnerungen als Liste aus [`TASK_ID`]. Sie gehört zur Datei: Sicherungen und Kopien behalten sie, wie zuvor
/// `reminders_sent`.
pub(crate) const SENT_KEY: &str = "remindersSent";
/// Ob dieses Gerät erinnert: `{"enabled": bool}`.
pub const SETTING: &str = "reminders";
/// Uhrzeit ganztägiger Aufgaben, `"HH:MM"`: geteilte Einstellung (`Store::shared_setting`).
pub const TIME_SETTING: &str = "reminderTime";
pub const DEFAULT_ALL_DAY_TIME: &str = "09:00";

/// Aufgabe und Fälligkeit; `t` hat die Spalten von `tasks` oder `reminders_sent`.
const TASK_ID: &str = "t.document_id || ':' || t.block_id || ':' || t.due_at";

pub(crate) fn key(document_id: &str, block_id: &str, due_at: i64) -> String {
    format!("{document_id}:{block_id}:{due_at}")
}

/// Bedingung für `tasks t`: An diese Fälligkeit hat das Gerät `?{device}` noch nicht erinnert.
pub(crate) fn not_sent(device: usize) -> String {
    format!(
        "{TASK_ID} NOT IN (SELECT j.value FROM settings s, json_each(s.value) j WHERE s.key = '{SENT_KEY}') \
         AND NOT EXISTS (SELECT 1 FROM reminders_sent r WHERE r.document_id = t.document_id \
                         AND r.block_id = t.block_id AND r.due_at = t.due_at AND r.origin_device = ?{device})"
    )
}

/// `HH:MM` → Millisekunden nach Tagesbeginn; `None` bei ungültiger Angabe.
pub fn parse_time(s: &str) -> Option<i64> {
    let (hs, ms) = s.trim().split_once(':')?;
    let digits = |p: &str| (1..=2).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit());
    if !digits(hs) || !digits(ms) {
        return None;
    }
    let (h, m): (i64, i64) = (hs.parse().ok()?, ms.parse().ok()?);
    (h < 24 && m < 60).then_some((h * 60 + m) * 60_000)
}

/// Nach dem Update: Alles, was die Bibliothek als verschickt nennt, gilt auch hier als gezeigt.
pub(crate) fn take_over_sent(conn: &Connection) -> Result<()> {
    let known: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM settings WHERE key = ?1)",
        [SENT_KEY],
        |r| r.get(0),
    )?;
    if known || crate::db::reads_only(conn)? {
        return Ok(());
    }
    conn.execute(
        &format!(
            "INSERT INTO settings (key, value) \
             SELECT ?1, json_group_array({TASK_ID}) FROM reminders_sent t"
        ),
        [SENT_KEY],
    )?;
    Ok(())
}

/// Für die Kopie, mit der ein Gerät einem Verbund beitritt: An alles, was `now` schon fällig ist, hat das andere
/// Gerät erinnert. Die Kopie ist schon auf dem aktuellen Schema (`db::open_copy`).
pub(crate) fn take_over_due(copy: &Connection, now: i64) -> Result<()> {
    let time = settings::read(copy, TIME_SETTING).unwrap_or_default();
    let offset = time.and_then(|t| parse_time(t.as_str()?));
    let offset = offset.or_else(|| parse_time(DEFAULT_ALL_DAY_TIME));
    copy.execute(
        &format!(
            "INSERT OR REPLACE INTO settings (key, value) SELECT ?1, json_group_array(k) FROM ( \
               SELECT {TASK_ID} AS k FROM reminders_sent t \
               UNION SELECT {TASK_ID} FROM tasks t WHERE {} <= ?2)",
            remind_at(3)
        ),
        params![SENT_KEY, now, offset],
    )?;
    Ok(())
}

/// Wann an eine Aufgabe erinnert wird; `?{offset}`: Uhrzeit für ganztägige ab Tagesbeginn.
pub(crate) fn remind_at(offset: usize) -> String {
    format!("t.due_at + CASE WHEN t.due_all_day THEN ?{offset} ELSE 0 END")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_times() {
        assert_eq!(parse_time("09:00"), Some(9 * 3_600_000));
        assert_eq!(parse_time(" 7:5 "), Some((7 * 60 + 5) * 60_000));
        assert_eq!(parse_time("23:59"), Some((23 * 60 + 59) * 60_000));
        for bad in ["24:00", "12:60", "9", "", "a:b", "-1:00", "12:005"] {
            assert_eq!(parse_time(bad), None, "{bad}");
        }
    }
}
