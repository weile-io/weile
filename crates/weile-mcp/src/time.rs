//! Zeitangaben für Agenten: ISO 8601 lesen, Unix-ms lesbar ausgeben.
//!
//! Agenten kommen mit ISO 8601 deutlich besser zurecht als mit Unix-Millisekunden. Angaben ohne
//! Offset gelten in der lokalen Zeitzone des Rechners, auf dem context läuft.

use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ZonedDateTime};

/// Lokale Zeitzone des Rechners.
pub fn local_tz() -> TimeZone {
    TimeZone::system()
}

/// IANA-Name der lokalen Zeitzone (für neue Dokumente), sonst `UTC`.
pub fn local_tz_name() -> String {
    local_tz().iana_name().unwrap_or("UTC").to_string()
}

/// Liest eine Zeitangabe. Erlaubt sind:
/// `2026-12-09T14:30:00Z`, `2026-12-09T14:30+01:00`, `2026-12-09T14:30[Europe/Berlin]`,
/// `2026-12-09T14:30` / `2026-12-09 14:30` (lokale Zeit) und `2026-12-09` (Tagesanfang bzw.
/// mit `end_of_day` das Tagesende).
pub fn parse(input: &str, tz: &TimeZone, end_of_day: bool) -> Result<i64, String> {
    let s = input.trim();
    if let Ok(z) = s.parse::<ZonedDateTime>() {
        return Ok(z.timestamp().as_millisecond());
    }
    if let Ok(t) = s.parse::<Timestamp>() {
        return Ok(t.as_millisecond());
    }
    // Reines Datum zuerst: jiff liest `2026-12-09` auch als DateTime (Mitternacht).
    let date_only = s.len() == 10 && !s.contains(['T', ' ']);
    if let (false, Ok(dt)) = (date_only, s.parse::<DateTime>()) {
        return dt
            .to_zoned_datetime(tz.clone())
            .map(|z| z.timestamp().as_millisecond())
            .map_err(|e| e.to_string());
    }
    if let Ok(d) = s.parse::<Date>() {
        let day = if end_of_day {
            d.tomorrow().map_err(|e| e.to_string())?
        } else {
            d
        };
        let ms = day
            .to_zoned_datetime(tz.clone())
            .map_err(|e| e.to_string())?
            .timestamp()
            .as_millisecond();
        return Ok(if end_of_day { ms - 1 } else { ms });
    }
    Err(format!(
        "Zeitangabe „{s}“ nicht verstanden. Erwartet ISO 8601, z. B. 2026-12-09, \
         2026-12-09T14:30 (lokale Zeit) oder 2026-12-09T14:30:00+01:00."
    ))
}

/// Unix-ms in der Zeitzone `tz_name` (Fallback: lokale Zone), z. B.
/// `2026-12-09 14:32 (Wed, +01:00 Europe/Berlin)`.
pub fn format(ms: i64, tz_name: &str) -> String {
    let Ok(ts) = Timestamp::from_millisecond(ms) else {
        return ms.to_string();
    };
    let tz = TimeZone::get(tz_name).unwrap_or_else(|_| local_tz());
    let z = ts.to_zoned_datetime(tz);
    let name = z.time_zone().iana_name().unwrap_or("");
    format!(
        "{} ({}, {} {})",
        z.strftime("%Y-%m-%d %H:%M"),
        z.strftime("%a"),
        z.strftime("%:z"),
        name
    )
    .replace(" )", ")")
}

/// Dauer in ms als kurze Angabe mit Vorzeichen, z. B. `-2 h 5 min` oder `+3 Tage`.
pub fn delta(ms: i64) -> String {
    let sign = if ms < 0 { "-" } else { "+" };
    let min = ms.unsigned_abs() / 60_000;
    let (d, h, m) = (min / 1440, (min / 60) % 24, min % 60);
    let text = if d >= 2 {
        format!("{d} Tage")
    } else if d == 1 {
        format!("1 Tag {h} h")
    } else if h > 0 {
        format!("{h} h {m} min")
    } else {
        format!("{m} min")
    };
    format!("{sign}{text}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn berlin() -> TimeZone {
        TimeZone::get("Europe/Berlin").unwrap()
    }

    #[test]
    fn parses_common_forms() {
        let tz = berlin();
        // 2026-12-09 13:30 UTC
        let utc = 1_796_823_000_000;
        assert_eq!(parse("2026-12-09T13:30:00Z", &tz, false), Ok(utc));
        assert_eq!(parse("2026-12-09T14:30+01:00", &tz, false), Ok(utc));
        assert_eq!(parse("2026-12-09T14:30", &tz, false), Ok(utc));
        assert_eq!(parse("2026-12-09 14:30", &tz, false), Ok(utc));
        assert_eq!(
            parse("2026-12-09T14:30[Europe/Berlin]", &tz, false),
            Ok(utc)
        );
        let start = parse("2026-12-09", &tz, false).unwrap();
        let end = parse("2026-12-09", &tz, true).unwrap();
        assert_eq!(end - start, 24 * 3_600_000 - 1);
        assert_eq!(start, utc - (14 * 60 + 30) * 60_000);
        assert!(parse("gestern", &tz, false).is_err());
    }

    #[test]
    fn formats_in_document_zone() {
        assert_eq!(
            format(1_796_823_000_000, "Europe/Berlin"),
            "2026-12-09 14:30 (Wed, +01:00 Europe/Berlin)"
        );
        assert_eq!(
            format(1_796_823_000_000, "UTC"),
            "2026-12-09 13:30 (Wed, +00:00 UTC)"
        );
    }

    #[test]
    fn formats_deltas() {
        assert_eq!(delta(-125 * 60_000), "-2 h 5 min");
        assert_eq!(delta(3 * 86_400_000), "+3 Tage");
        assert_eq!(delta(30 * 60_000), "+30 min");
        assert_eq!(delta(26 * 3_600_000), "+1 Tag 2 h");
    }
}
