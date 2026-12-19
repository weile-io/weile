//! Kalender-Abos: iCalendar (RFC 5545) lesen und Termine in einem Zeitfenster aufzählen.
//!
//! Bewusst eine Teilmenge, die für Termin-Kalender (Google, Outlook/Exchange, Apple, Nextcloud)
//! reicht:
//! - `VEVENT` mit `UID`, `DTSTART`, `DTEND` oder `DURATION`, `SUMMARY`, `LOCATION`,
//!   `DESCRIPTION`, `STATUS`, `ORGANIZER`, `ATTENDEE`; ganztägige Termine (`VALUE=DATE`).
//! - Zeiten in UTC (`…Z`), mit `TZID` (IANA-Namen und die gängigen Windows-Namen von Outlook)
//!   oder ohne Zone (gilt dann lokal).
//! - Wiederholungen `RRULE` mit `FREQ=DAILY|WEEKLY|MONTHLY|YEARLY`, `INTERVAL`, `COUNT`,
//!   `UNTIL`, `BYDAY` (auch `2MO`, `-1FR`), `BYMONTHDAY`, `BYMONTH`, `BYSETPOS`, `WKST`;
//!   dazu `RDATE`, `EXDATE` und geänderte bzw. abgesagte Einzeltermine (`RECURRENCE-ID`).
//!
//! Nicht unterstützt: `FREQ=HOURLY|MINUTELY|SECONDLY` (dann nur der erste Termin), `BYWEEKNO`,
//! `BYYEARDAY`, `EXRULE` (veraltet), `RANGE=THISANDFUTURE`.

use jiff::civil::{Date, DateTime, Weekday};
use jiff::tz::TimeZone;
use jiff::Span;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Höchstens so viele Termine je Kalender und Abruf.
pub const MAX_INSTANCES: usize = 5000;
/// Höchstens so viele Perioden (Tage, Wochen, …) je Wiederholungsregel.
const MAX_PERIODS: i64 = 50_000;
const DAY_MS: i64 = 86_400_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Attendee {
    pub name: String,
    /// Kleingeschrieben; leer, wenn keine `mailto:`-Adresse angegeben ist.
    pub email: String,
}

/// Ein einzelner Termin (bei Serien: ein Vorkommen).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventInstance {
    pub uid: String,
    /// Ursprünglicher Beginn des Vorkommens einer Serie (Unix-ms); 0 bei Einzelterminen. Bleibt
    /// gleich, wenn ein Vorkommen verschoben wird, und dient mit `uid` als Schlüssel.
    pub instance: i64,
    pub start_at: i64,
    pub end_at: i64,
    pub all_day: bool,
    /// IANA-Zone des Termins (leer bei ganztägigen und lokalen Zeiten).
    pub tz: String,
    pub summary: String,
    pub location: String,
    pub description: String,
    /// Teilnehmer einschließlich Organisator, ohne Räume und Ressourcen, je Adresse einmal.
    pub attendees: Vec<Attendee>,
}

/// Ergebnis des Lesens: Termine im Fenster und Hinweise (z. B. unbekannte Zeitzonen).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Parsed {
    pub events: Vec<EventInstance>,
    pub warnings: Vec<String>,
}

// ------------------------------------------------------------------------------ Zeilen

#[derive(Debug, Clone)]
struct Line {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

impl Line {
    fn param(&self, key: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }
}

/// Fortsetzungszeilen (beginnen mit Leerzeichen oder Tab) anhängen, CRLF/LF beide erlaubt.
fn unfold(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(rest) = raw.strip_prefix([' ', '\t']) {
            if let Some(last) = out.last_mut() {
                last.push_str(rest);
                continue;
            }
        }
        if !raw.is_empty() {
            out.push(raw.to_string());
        }
    }
    out
}

/// `NAME;P1=a;P2="b:c":Wert` → Name, Parameter, Wert (Doppelpunkte in Anführungszeichen zählen nicht).
fn parse_line(s: &str) -> Option<Line> {
    let mut in_quotes = false;
    let mut colon = None;
    for (i, c) in s.char_indices() {
        match c {
            '"' => in_quotes = !in_quotes,
            ':' if !in_quotes => {
                colon = Some(i);
                break;
            }
            _ => {}
        }
    }
    let colon = colon?;
    let head = &s[..colon];
    let value = s[colon + 1..].to_string();
    let mut parts = Vec::new();
    let mut cur = String::new();
    in_quotes = false;
    for c in head.chars() {
        match c {
            '"' => in_quotes = !in_quotes,
            ';' if !in_quotes => parts.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    parts.push(cur);
    let name = parts.remove(0).to_ascii_uppercase();
    let params = parts
        .into_iter()
        .filter_map(|p| {
            let (k, v) = p.split_once('=')?;
            Some((k.trim().to_ascii_uppercase(), v.trim().to_string()))
        })
        .collect();
    Some(Line {
        name,
        params,
        value,
    })
}

/// Text-Werte: `\n`, `\,`, `\;`, `\\`.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

// ------------------------------------------------------------------------------ Zeiten

/// Beginn, Ende oder Ausnahme eines Termins.
#[derive(Debug, Clone, PartialEq)]
enum When {
    Date(Date),
    /// Ortszeit mit Zone (UTC für `…Z`).
    At(DateTime, TimeZone),
}

impl When {
    fn date(&self) -> Date {
        match self {
            When::Date(d) => *d,
            When::At(dt, _) => dt.date(),
        }
    }

    fn millis(&self, local: &TimeZone) -> Option<i64> {
        let (dt, tz) = match self {
            When::Date(d) => (d.to_datetime(jiff::civil::Time::midnight()), local),
            When::At(dt, tz) => (*dt, tz),
        };
        Some(
            dt.to_zoned_datetime(tz.clone())
                .ok()?
                .timestamp()
                .as_millisecond(),
        )
    }
}

fn digits(s: &str) -> Option<i64> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

fn parse_date(s: &str) -> Option<Date> {
    if s.len() != 8 {
        return None;
    }
    Date::new(
        digits(&s[0..4])? as i16,
        digits(&s[4..6])? as i8,
        digits(&s[6..8])? as i8,
    )
    .ok()
}

/// `20261217T093000` (optional mit `Z`).
fn parse_datetime(s: &str) -> Option<(DateTime, bool)> {
    let (s, utc) = match s.strip_suffix(['Z', 'z']) {
        Some(rest) => (rest, true),
        None => (s, false),
    };
    let (d, t) = s.split_once(['T', 't'])?;
    if t.len() < 6 {
        return None;
    }
    let date = parse_date(d)?;
    let time = jiff::civil::Time::new(
        digits(&t[0..2])? as i8,
        digits(&t[2..4])? as i8,
        (digits(&t[4..6])?).min(59) as i8,
        0,
    )
    .ok()?;
    Some((date.to_datetime(time), utc))
}

/// Liest einen Zeitwert (eine Angabe, ohne Kommalisten).
fn parse_when(value: &str, tzid: Option<&str>, zones: &mut Zones) -> Option<When> {
    let value = value.trim();
    if !value.contains(['T', 't']) {
        return parse_date(value).map(When::Date);
    }
    let (dt, utc) = parse_datetime(value)?;
    let tz = if utc {
        TimeZone::UTC
    } else if let Some(id) = tzid {
        zones.get(id)
    } else {
        zones.local.clone()
    };
    Some(When::At(dt, tz))
}

/// `PT1H30M`, `P1D`, `P2W`, `-PT15M` → Millisekunden.
fn parse_duration(s: &str) -> Option<i64> {
    let s = s.trim();
    let (sign, s) = match s.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, s.strip_prefix('+').unwrap_or(s)),
    };
    let s = s.strip_prefix(['P', 'p'])?;
    let mut total = 0i64;
    let mut num = String::new();
    let mut in_time = false;
    for c in s.chars() {
        match c.to_ascii_uppercase() {
            'T' => in_time = true,
            '0'..='9' => num.push(c),
            unit => {
                let n: i64 = num.parse().ok()?;
                num.clear();
                total += n * match (unit, in_time) {
                    ('W', false) => 7 * DAY_MS,
                    ('D', false) => DAY_MS,
                    ('H', true) => 3_600_000,
                    ('M', true) => 60_000,
                    ('S', true) => 1000,
                    _ => return None,
                };
            }
        }
    }
    num.is_empty().then_some(sign * total)
}

/// Zeitzonen nach `TZID`, mit Zwischenspeicher und Hinweisen für unbekannte.
struct Zones {
    local: TimeZone,
    cache: HashMap<String, TimeZone>,
    /// `TZID` → IANA-Name aus `X-LIC-LOCATION` der `VTIMEZONE` (Thunderbird, Lightning).
    hints: HashMap<String, String>,
    unknown: Vec<String>,
}

impl Zones {
    fn get(&mut self, id: &str) -> TimeZone {
        let id = id.trim().trim_matches('"');
        if let Some(tz) = self.cache.get(id) {
            return tz.clone();
        }
        let tz = resolve_tz(id, self.hints.get(id).map(String::as_str)).unwrap_or_else(|| {
            if !self.unknown.iter().any(|u| u == id) {
                self.unknown.push(id.to_string());
            }
            self.local.clone()
        });
        self.cache.insert(id.to_string(), tz.clone());
        tz
    }
}

/// IANA-Name, Windows-Name (Outlook/Exchange) oder ein Pfad, der auf einen IANA-Namen endet
/// (`/mozilla.org/20050126_1/Europe/Berlin`).
fn resolve_tz(id: &str, hint: Option<&str>) -> Option<TimeZone> {
    if let Ok(tz) = TimeZone::get(id) {
        return Some(tz);
    }
    if let Some(iana) = windows_zone(id) {
        return TimeZone::get(iana).ok();
    }
    let parts: Vec<&str> = id.split('/').filter(|p| !p.is_empty()).collect();
    for n in [3, 2, 1] {
        if parts.len() >= n {
            if let Ok(tz) = TimeZone::get(&parts[parts.len() - n..].join("/")) {
                return Some(tz);
            }
        }
    }
    hint.and_then(|h| TimeZone::get(h).ok())
}

/// Gängige Windows-Zeitzonennamen → IANA (Auszug aus CLDR `windowsZones.xml`, Gebiet „001“).
/// Outlook schreibt auch Anzeigenamen wie „(UTC+01:00) Amsterdam, Berlin, …“; die werden über
/// die enthaltenen Städte erkannt.
fn windows_zone(id: &str) -> Option<&'static str> {
    const MAP: &[(&str, &str)] = &[
        ("W. Europe Standard Time", "Europe/Berlin"),
        ("Central Europe Standard Time", "Europe/Budapest"),
        ("Central European Standard Time", "Europe/Warsaw"),
        ("Romance Standard Time", "Europe/Paris"),
        ("GMT Standard Time", "Europe/London"),
        ("Greenwich Standard Time", "Atlantic/Reykjavik"),
        ("E. Europe Standard Time", "Europe/Chisinau"),
        ("FLE Standard Time", "Europe/Kiev"),
        ("GTB Standard Time", "Europe/Bucharest"),
        ("Turkey Standard Time", "Europe/Istanbul"),
        ("Russian Standard Time", "Europe/Moscow"),
        ("Israel Standard Time", "Asia/Jerusalem"),
        ("South Africa Standard Time", "Africa/Johannesburg"),
        ("Arabian Standard Time", "Asia/Dubai"),
        ("India Standard Time", "Asia/Calcutta"),
        ("China Standard Time", "Asia/Shanghai"),
        ("Singapore Standard Time", "Asia/Singapore"),
        ("Tokyo Standard Time", "Asia/Tokyo"),
        ("Korea Standard Time", "Asia/Seoul"),
        ("AUS Eastern Standard Time", "Australia/Sydney"),
        ("New Zealand Standard Time", "Pacific/Auckland"),
        ("Eastern Standard Time", "America/New_York"),
        ("Central Standard Time", "America/Chicago"),
        ("Mountain Standard Time", "America/Denver"),
        ("US Mountain Standard Time", "America/Phoenix"),
        ("Pacific Standard Time", "America/Los_Angeles"),
        ("Alaskan Standard Time", "America/Anchorage"),
        ("Hawaiian Standard Time", "Pacific/Honolulu"),
        ("Atlantic Standard Time", "America/Halifax"),
        ("E. South America Standard Time", "America/Sao_Paulo"),
        ("UTC", "UTC"),
        ("Coordinated Universal Time", "UTC"),
    ];
    if let Some((_, iana)) = MAP.iter().find(|(w, _)| w.eq_ignore_ascii_case(id)) {
        return Some(iana);
    }
    // Anzeigenamen „(UTC+01:00) Amsterdam, Berlin, Bern, Rom, Stockholm, Wien“.
    const CITIES: &[(&str, &str)] = &[
        ("Berlin", "Europe/Berlin"),
        ("Brussels", "Europe/Brussels"),
        ("Brüssel", "Europe/Brussels"),
        ("Paris", "Europe/Paris"),
        ("Budapest", "Europe/Budapest"),
        ("Prague", "Europe/Prague"),
        ("Prag", "Europe/Prague"),
        ("Warsaw", "Europe/Warsaw"),
        ("Warschau", "Europe/Warsaw"),
        ("London", "Europe/London"),
        ("Helsinki", "Europe/Helsinki"),
        ("Athens", "Europe/Athens"),
        ("Athen", "Europe/Athens"),
        ("Moscow", "Europe/Moscow"),
        ("Moskau", "Europe/Moscow"),
        ("Eastern Time", "America/New_York"),
        ("Central Time", "America/Chicago"),
        ("Mountain Time", "America/Denver"),
        ("Pacific Time", "America/Los_Angeles"),
    ];
    if id.starts_with("(UTC") || id.starts_with("(GMT") {
        return CITIES.iter().find(|(c, _)| id.contains(c)).map(|(_, z)| *z);
    }
    None
}

// ------------------------------------------------------------------------------ Termine

#[derive(Debug, Clone, Default)]
struct RawEvent {
    uid: String,
    start: Option<When>,
    end: Option<When>,
    duration: Option<i64>,
    rrule: Option<String>,
    rdates: Vec<When>,
    exdates: Vec<When>,
    recurrence_id: Option<When>,
    summary: String,
    location: String,
    description: String,
    status: String,
    attendees: Vec<Attendee>,
}

fn attendee(line: &Line) -> Option<Attendee> {
    let cutype = line.param("CUTYPE").unwrap_or("").to_ascii_uppercase();
    if cutype == "ROOM" || cutype == "RESOURCE" {
        return None;
    }
    let value = line.value.trim();
    let email = value
        .get(..7)
        .filter(|p| p.eq_ignore_ascii_case("mailto:"))
        .map(|_| value[7..].trim().to_lowercase())
        .unwrap_or_default();
    let name = line
        .param("CN")
        .map(|n| unescape(n.trim_matches('"')))
        .unwrap_or_default();
    (!name.is_empty() || !email.is_empty()).then_some(Attendee { name, email })
}

fn push_attendee(list: &mut Vec<Attendee>, a: Attendee) {
    let dup = list.iter_mut().find(|x| {
        (!a.email.is_empty() && x.email == a.email) || (a.email.is_empty() && x.name == a.name)
    });
    match dup {
        Some(x) if x.name.is_empty() => x.name = a.name,
        Some(_) => {}
        None => list.push(a),
    }
}

/// Werte mit Kommalisten (`EXDATE`, `RDATE`) aufteilen.
fn whens(line: &Line, zones: &mut Zones) -> Vec<When> {
    line.value
        .split(',')
        .filter_map(|v| parse_when(v, line.param("TZID"), zones))
        .collect()
}

fn read_events(text: &str, zones: &mut Zones) -> Vec<RawEvent> {
    let lines: Vec<Line> = unfold(text).iter().filter_map(|l| parse_line(l)).collect();
    // Erst die Hinweise aus VTIMEZONE einsammeln (X-LIC-LOCATION).
    let mut tzid: Option<String> = None;
    for l in &lines {
        match (l.name.as_str(), l.value.to_ascii_uppercase().as_str()) {
            ("BEGIN", "VTIMEZONE") => tzid = None,
            ("TZID", _) => tzid = Some(l.value.trim().to_string()),
            ("X-LIC-LOCATION", _) => {
                if let Some(id) = &tzid {
                    zones.hints.insert(id.clone(), l.value.trim().to_string());
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    let mut cur: Option<RawEvent> = None;
    // Verschachtelte Komponenten (VALARM) innerhalb eines VEVENT überspringen.
    let mut nested = 0;
    for l in &lines {
        let upper = l.value.trim().to_ascii_uppercase();
        match l.name.as_str() {
            "BEGIN" if upper == "VEVENT" && cur.is_none() => cur = Some(RawEvent::default()),
            "BEGIN" if cur.is_some() => nested += 1,
            "END" if cur.is_some() && nested > 0 => nested -= 1,
            "END" if upper == "VEVENT" => {
                if let Some(e) = cur.take() {
                    out.push(e);
                }
            }
            _ if nested > 0 => {}
            name => {
                let Some(e) = cur.as_mut() else { continue };
                let tzid = l.param("TZID");
                match name {
                    "UID" => e.uid = l.value.trim().to_string(),
                    "DTSTART" => e.start = parse_when(&l.value, tzid, zones),
                    "DTEND" => e.end = parse_when(&l.value, tzid, zones),
                    "DURATION" => e.duration = parse_duration(&l.value),
                    "RRULE" => e.rrule = Some(l.value.trim().to_string()),
                    "RDATE" => e.rdates.extend(whens(l, zones)),
                    "EXDATE" => e.exdates.extend(whens(l, zones)),
                    "RECURRENCE-ID" => e.recurrence_id = parse_when(&l.value, tzid, zones),
                    "SUMMARY" => e.summary = unescape(&l.value),
                    "LOCATION" => e.location = unescape(&l.value),
                    "DESCRIPTION" => e.description = unescape(&l.value),
                    "STATUS" => e.status = upper,
                    "ORGANIZER" | "ATTENDEE" => {
                        if let Some(a) = attendee(l) {
                            push_attendee(&mut e.attendees, a);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    out
}

// ------------------------------------------------------------------------------ Wiederholungen

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Debug, Clone)]
struct Rule {
    freq: Freq,
    interval: i64,
    count: Option<i64>,
    until: Option<When>,
    by_day: Vec<(Option<i8>, Weekday)>,
    by_month_day: Vec<i8>,
    by_month: Vec<i8>,
    by_set_pos: Vec<i32>,
    week_start: Weekday,
}

fn weekday(s: &str) -> Option<Weekday> {
    Some(match s.to_ascii_uppercase().as_str() {
        "MO" => Weekday::Monday,
        "TU" => Weekday::Tuesday,
        "WE" => Weekday::Wednesday,
        "TH" => Weekday::Thursday,
        "FR" => Weekday::Friday,
        "SA" => Weekday::Saturday,
        "SU" => Weekday::Sunday,
        _ => return None,
    })
}

/// `None` bei nicht unterstützter Frequenz: dann gilt nur der erste Termin.
fn parse_rule(s: &str, zones: &mut Zones) -> Option<Rule> {
    let mut rule = Rule {
        freq: Freq::Daily,
        interval: 1,
        count: None,
        until: None,
        by_day: Vec::new(),
        by_month_day: Vec::new(),
        by_month: Vec::new(),
        by_set_pos: Vec::new(),
        week_start: Weekday::Monday,
    };
    let mut freq = None;
    for part in s.split(';') {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        let list = || v.split(',').map(str::trim).filter(|x| !x.is_empty());
        match k.trim().to_ascii_uppercase().as_str() {
            "FREQ" => {
                freq = match v.trim().to_ascii_uppercase().as_str() {
                    "DAILY" => Some(Freq::Daily),
                    "WEEKLY" => Some(Freq::Weekly),
                    "MONTHLY" => Some(Freq::Monthly),
                    "YEARLY" => Some(Freq::Yearly),
                    _ => None,
                }
            }
            "INTERVAL" => rule.interval = v.trim().parse().unwrap_or(1).max(1),
            "COUNT" => rule.count = v.trim().parse().ok(),
            // UNTIL ohne Zone gilt in der Zone des Beginns; das setzt `expand` ein.
            "UNTIL" => rule.until = parse_when(v, None, zones),
            "BYDAY" => {
                rule.by_day = list()
                    .filter_map(|d| {
                        let (n, w) = d.split_at(d.len().saturating_sub(2));
                        let wd = weekday(w)?;
                        let n = if n.is_empty() {
                            None
                        } else {
                            Some(n.parse::<i8>().ok()?)
                        };
                        Some((n, wd))
                    })
                    .collect()
            }
            "BYMONTHDAY" => rule.by_month_day = list().filter_map(|d| d.parse().ok()).collect(),
            "BYMONTH" => rule.by_month = list().filter_map(|d| d.parse().ok()).collect(),
            "BYSETPOS" => rule.by_set_pos = list().filter_map(|d| d.parse().ok()).collect(),
            "WKST" => rule.week_start = weekday(v.trim()).unwrap_or(Weekday::Monday),
            _ => {}
        }
    }
    rule.freq = freq?;
    Some(rule)
}

fn add_days(d: Date, n: i64) -> Option<Date> {
    d.checked_add(Span::new().try_days(n).ok()?).ok()
}

/// Tage von `from` (Wochenbeginn) bis `wd`, 0–6.
fn days_after(from: Weekday, wd: Weekday) -> i64 {
    (wd as i64 - from as i64).rem_euclid(7)
}

/// Monat `n` Monate nach (Jahr, Monat).
fn add_months(year: i16, month: i8, n: i64) -> Option<(i16, i8)> {
    let total = year as i64 * 12 + (month as i64 - 1) + n;
    let y = total.div_euclid(12);
    (y <= 9999).then(|| (y as i16, (total.rem_euclid(12) + 1) as i8))
}

/// Tage eines Monats nach `BYMONTHDAY`/`BYDAY` (ohne beides: `default_day`).
fn month_days(rule: &Rule, year: i16, month: i8, default_day: i8) -> Vec<Date> {
    let Ok(first) = Date::new(year, month, 1) else {
        return Vec::new();
    };
    let len = first.days_in_month();
    let mut out = Vec::new();
    if !rule.by_month_day.is_empty() {
        for &md in &rule.by_month_day {
            let day = if md < 0 { len + md + 1 } else { md };
            if let Ok(d) = Date::new(year, month, day) {
                if rule.by_day.is_empty() || rule.by_day.iter().any(|(_, w)| *w == d.weekday()) {
                    out.push(d);
                }
            }
        }
    } else if !rule.by_day.is_empty() {
        for &(n, wd) in &rule.by_day {
            match n {
                Some(n) => out.extend(first.nth_weekday_of_month(n, wd).ok()),
                None => {
                    let mut d = add_days(first, days_after(first.weekday(), wd));
                    while let Some(x) = d.filter(|x| x.month() == month) {
                        out.push(x);
                        d = add_days(x, 7);
                    }
                }
            }
        }
    } else if let Ok(d) = Date::new(year, month, default_day) {
        out.push(d);
    }
    out
}

/// Kandidaten der Periode `k` (0 = die Periode von DTSTART), aufsteigend, nach `BYSETPOS`.
fn period(rule: &Rule, start: Date, k: i64) -> Vec<Date> {
    let n = k * rule.interval;
    let month_ok = |d: &Date| rule.by_month.is_empty() || rule.by_month.contains(&d.month());
    let mut days: Vec<Date> = match rule.freq {
        Freq::Daily => add_days(start, n)
            .into_iter()
            .filter(|d| month_ok(d))
            .filter(|d| {
                rule.by_day.is_empty() || rule.by_day.iter().any(|(_, w)| *w == d.weekday())
            })
            .filter(|d| {
                rule.by_month_day.is_empty()
                    || rule.by_month_day.iter().any(|&md| {
                        md == d.day() || (md < 0 && d.days_in_month() + md + 1 == d.day())
                    })
            })
            .collect(),
        Freq::Weekly => {
            let Some(week) = add_days(start, -days_after(rule.week_start, start.weekday()) + 7 * n)
            else {
                return Vec::new();
            };
            let wds: Vec<Weekday> = if rule.by_day.is_empty() {
                vec![start.weekday()]
            } else {
                rule.by_day.iter().map(|(_, w)| *w).collect()
            };
            wds.into_iter()
                .filter_map(|w| add_days(week, days_after(rule.week_start, w)))
                .filter(|d| month_ok(d))
                .collect()
        }
        Freq::Monthly => match add_months(start.year(), start.month(), n) {
            Some((y, m)) if rule.by_month.is_empty() || rule.by_month.contains(&m) => {
                month_days(rule, y, m, start.day())
            }
            _ => Vec::new(),
        },
        Freq::Yearly => {
            let y = start.year() as i64 + n;
            if y > 9999 {
                return Vec::new();
            }
            let y = y as i16;
            let months = if rule.by_month.is_empty() {
                vec![start.month()]
            } else {
                rule.by_month.clone()
            };
            if rule.by_month.is_empty() && rule.by_month_day.is_empty() && !rule.by_day.is_empty() {
                // BYDAY im Jahr ohne Monat, z. B. `20MO` = 20. Montag des Jahres.
                year_days(rule, y)
            } else {
                months
                    .into_iter()
                    .flat_map(|m| month_days(rule, y, m, start.day()))
                    .collect()
            }
        }
    };
    days.sort();
    days.dedup();
    if rule.by_set_pos.is_empty() {
        return days;
    }
    let len = days.len() as i32;
    let mut picked: Vec<Date> = rule
        .by_set_pos
        .iter()
        .filter_map(|&p| {
            let i = if p < 0 { len + p } else { p - 1 };
            (0..len).contains(&i).then(|| days[i as usize])
        })
        .collect();
    picked.sort();
    picked.dedup();
    picked
}

fn year_days(rule: &Rule, year: i16) -> Vec<Date> {
    let (Ok(first), Ok(last)) = (Date::new(year, 1, 1), Date::new(year, 12, 31)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for &(n, wd) in &rule.by_day {
        let first_wd = add_days(first, days_after(first.weekday(), wd));
        match n {
            Some(n) if n > 0 => out.extend(first_wd.and_then(|d| add_days(d, 7 * (n as i64 - 1)))),
            Some(n) => {
                let last_wd = add_days(last, -days_after(wd, last.weekday()));
                out.extend(last_wd.and_then(|d| add_days(d, 7 * (n as i64 + 1))));
            }
            None => {
                let mut d = first_wd;
                while let Some(x) = d.filter(|x| x.year() == year) {
                    out.push(x);
                    d = add_days(x, 7);
                }
            }
        }
    }
    out.retain(|d| d.year() == year);
    out
}

/// Beginne aller Vorkommen bis `to` (ms), ab DTSTART, unter Beachtung von COUNT und UNTIL.
fn expand_rule(rule: &Rule, start: &When, to: i64, local: &TimeZone) -> Vec<When> {
    let mut out = Vec::new();
    let start_date = start.date();
    let make = |d: Date| match start {
        When::Date(_) => When::Date(d),
        When::At(dt, tz) => When::At(d.to_datetime(dt.time()), tz.clone()),
    };
    let until_ms = rule.until.as_ref().and_then(|u| match (u, start) {
        // UNTIL als Datum: der ganze Tag zählt mit.
        (When::Date(d), _) => add_days(*d, 1)
            .map(When::Date)
            .and_then(|w| w.millis(local))
            .map(|ms| ms - 1),
        // UNTIL ohne Zone (nicht UTC) gilt in der Zone von DTSTART.
        (When::At(dt, tz), When::At(_, stz)) if *tz != TimeZone::UTC => {
            When::At(*dt, stz.clone()).millis(local)
        }
        (w, _) => w.millis(local),
    });
    let mut count = 0;
    for k in 0..MAX_PERIODS {
        let days = period(rule, start_date, k);
        for d in days {
            if d < start_date {
                continue;
            }
            let w = make(d);
            let Some(ms) = w.millis(local) else { continue };
            if until_ms.is_some_and(|u| ms > u) || ms >= to {
                return out;
            }
            count += 1;
            if rule.count.is_some_and(|c| count > c) {
                return out;
            }
            out.push(w);
        }
        // Schutz gegen Regeln, die nie (mehr) treffen, z. B. BYMONTHDAY=31 mit BYMONTH=2.
        if let Some(ms) = make(period_floor(rule, start_date, k)).millis(local) {
            if ms >= to {
                break;
            }
        }
    }
    out
}

/// Erster Tag der Periode `k` (für den Abbruch der Schleife).
fn period_floor(rule: &Rule, start: Date, k: i64) -> Date {
    let n = k * rule.interval;
    let fallback = Date::new(9999, 12, 31).expect("gültig");
    match rule.freq {
        Freq::Daily => add_days(start, n),
        Freq::Weekly => add_days(start, 7 * n - 6),
        Freq::Monthly => {
            add_months(start.year(), start.month(), n).and_then(|(y, m)| Date::new(y, m, 1).ok())
        }
        Freq::Yearly => Date::new((start.year() as i64 + n).min(9999) as i16, 1, 1).ok(),
    }
    .unwrap_or(fallback)
}

// ------------------------------------------------------------------------------ Auswertung

/// Liest iCalendar-Text und liefert alle Termine, die das Fenster `[from, to)` berühren
/// (Unix-ms). Ganztägige und zonenlose Zeiten gelten in `local`. Höchstens [`MAX_INSTANCES`].
pub fn parse(text: &str, from: i64, to: i64, local: &TimeZone) -> Parsed {
    let mut zones = Zones {
        local: local.clone(),
        cache: HashMap::new(),
        hints: HashMap::new(),
        unknown: Vec::new(),
    };
    let raw = read_events(text, &mut zones);
    let mut warnings = Vec::new();

    // Geänderte Einzeltermine je Serie: UID → (ursprünglicher Beginn → Termin).
    let mut overrides: HashMap<String, Vec<(i64, RawEvent)>> = HashMap::new();
    let mut masters = Vec::new();
    for e in raw {
        if e.uid.is_empty() || e.start.is_none() {
            continue;
        }
        match e.recurrence_id.as_ref().and_then(|r| r.millis(local)) {
            Some(rid) => overrides.entry(e.uid.clone()).or_default().push((rid, e)),
            None => masters.push(e),
        }
    }

    let mut events = Vec::new();
    let mut unsupported = 0;
    for m in &masters {
        if m.status == "CANCELLED" {
            continue;
        }
        let start = m.start.clone().expect("geprüft");
        let mut starts: Vec<When> = match m.rrule.as_deref() {
            Some(r) => match parse_rule(r, &mut zones) {
                Some(rule) => expand_rule(&rule, &start, to, local),
                None => {
                    unsupported += 1;
                    vec![start.clone()]
                }
            },
            None => vec![start.clone()],
        };
        starts.extend(m.rdates.iter().cloned());
        let recurring = m.rrule.is_some() || !m.rdates.is_empty();
        let ex: Vec<i64> = m.exdates.iter().filter_map(|w| w.millis(local)).collect();
        let ex_days: Vec<Date> = m
            .exdates
            .iter()
            .filter(|w| matches!(w, When::Date(_)))
            .map(|w| w.date())
            .collect();
        let mut seen = std::collections::HashSet::new();
        let ovr = overrides.get(&m.uid);
        for w in starts {
            let Some(ms) = w.millis(local) else { continue };
            if !seen.insert(ms) || ex.contains(&ms) || ex_days.contains(&w.date()) {
                continue;
            }
            let instance = if recurring { ms } else { 0 };
            // Ein geänderter Einzeltermin ersetzt das Vorkommen (abgesagt: entfällt).
            if let Some((_, o)) = ovr.and_then(|v| v.iter().find(|(rid, _)| *rid == ms)) {
                if o.status != "CANCELLED" {
                    events.extend(instance_of(
                        o,
                        o.start.as_ref().expect("geprüft"),
                        instance,
                        local,
                    ));
                }
                continue;
            }
            events.extend(instance_of(m, &w, instance, local));
        }
        // Verschobene Einzeltermine, deren ursprünglicher Termin nicht erzeugt wurde
        // (z. B. außerhalb des Fensters, aber in es hinein verschoben).
        if let Some(list) = ovr {
            for (rid, o) in list {
                if !seen.contains(rid) && o.status != "CANCELLED" {
                    let instance = if recurring { *rid } else { 0 };
                    events.extend(instance_of(
                        o,
                        o.start.as_ref().expect("geprüft"),
                        instance,
                        local,
                    ));
                }
            }
        }
    }
    // Im Fenster: beginnt vor dessen Ende und endet nach dessen Anfang (ohne Dauer: beginnt darin).
    events.retain(|e| {
        e.start_at < to && (e.end_at > from || (e.end_at == e.start_at && e.start_at >= from))
    });
    events.sort_by(|a, b| a.start_at.cmp(&b.start_at).then(a.uid.cmp(&b.uid)));
    if events.len() > MAX_INSTANCES {
        warnings.push(crate::tr!(
            "Mehr als {} Termine; nur die ersten werden gezeigt.",
            "More than {} events; only the first are shown.",
            MAX_INSTANCES
        ));
        events.truncate(MAX_INSTANCES);
    }
    if !zones.unknown.is_empty() {
        warnings.push(crate::tr!(
            "Unbekannte Zeitzone, als lokale Zeit gelesen: {}",
            "Unknown time zone, read as local time: {}",
            zones.unknown.join(", ")
        ));
    }
    if unsupported > 0 {
        warnings.push(crate::tr!(
            "{} Serien mit nicht unterstützter Wiederholung (nur der erste Termin)",
            "{} series with unsupported recurrence (first event only)",
            unsupported
        ));
    }
    Parsed { events, warnings }
}

fn instance_of(
    e: &RawEvent,
    start: &When,
    instance: i64,
    local: &TimeZone,
) -> Option<EventInstance> {
    let start_at = start.millis(local)?;
    let all_day = matches!(start, When::Date(_));
    // Dauer aus dem Haupttermin (DTEND − DTSTART bzw. DURATION), bei Ganztägigen in Tagen.
    let base = e.start.as_ref()?;
    let end_at = match (&e.end, e.duration) {
        (Some(end), _) if all_day => {
            let days = (end.date() - base.date()).get_days().max(1) as i64;
            add_days(start.date(), days)
                .map(When::Date)?
                .millis(local)?
        }
        (Some(end), _) => start_at + (end.millis(local)? - base.millis(local)?).max(0),
        (None, Some(d)) if all_day => add_days(start.date(), (d / DAY_MS).max(1))
            .map(When::Date)?
            .millis(local)?,
        (None, Some(d)) => start_at + d.max(0),
        (None, None) if all_day => add_days(start.date(), 1).map(When::Date)?.millis(local)?,
        (None, None) => start_at,
    };
    let tz = match start {
        When::At(_, tz) => tz.iana_name().unwrap_or("").to_string(),
        When::Date(_) => String::new(),
    };
    Some(EventInstance {
        uid: e.uid.clone(),
        instance,
        start_at,
        end_at,
        all_day,
        tz,
        summary: e.summary.clone(),
        location: e.location.clone(),
        description: e.description.clone(),
        attendees: e.attendees.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn berlin() -> TimeZone {
        TimeZone::get("Europe/Berlin").unwrap()
    }

    /// Ortszeit in Berlin → Unix-ms.
    fn at(y: i16, m: i8, d: i8, h: i8, mi: i8) -> i64 {
        jiff::civil::date(y, m, d)
            .at(h, mi, 0, 0)
            .to_zoned_datetime(berlin())
            .unwrap()
            .timestamp()
            .as_millisecond()
    }

    fn cal(events: &str) -> String {
        format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Test//DE\r\n{events}END:VCALENDAR\r\n")
    }

    fn year() -> (i64, i64) {
        (at(2026, 1, 1, 0, 0), at(2027, 12, 31, 0, 0))
    }

    fn starts(p: &Parsed) -> Vec<i64> {
        p.events.iter().map(|e| e.start_at).collect()
    }

    #[test]
    fn reads_a_simple_event_with_folding_escapes_and_attendees() {
        let text = cal(
            "BEGIN:VEVENT\r\nUID:a1\r\nDTSTART;TZID=Europe/Berlin:20261217T093000\r\n\
             DTEND;TZID=Europe/Berlin:20261217T103000\r\nSUMMARY:Jour fixe\\, Einkauf\r\n\
             LOCATION:Raum 3\\; 2. OG\r\nDESCRIPTION:Erste Zeile\\nzweite Zei\r\n le\r\n\
             ORGANIZER;CN=Anna Berger:mailto:Anna.Berger@example.org\r\n\
             ATTENDEE;CN=\"Berger, Anna\";ROLE=CHAIR:mailto:anna.berger@example.org\r\n\
             ATTENDEE;CUTYPE=ROOM;CN=Raum 3:mailto:raum3@example.org\r\n\
             ATTENDEE;CN=Sepp Huber;PARTSTAT=ACCEPTED:MAILTO:sepp@example.org\r\n\
             ATTENDEE:mailto:ohne.name@example.org\r\n\
             BEGIN:VALARM\r\nTRIGGER:-PT15M\r\nACTION:DISPLAY\r\nDESCRIPTION:Erinnerung\r\nEND:VALARM\r\n\
             END:VEVENT\r\n",
        );
        let (from, to) = year();
        let p = parse(&text, from, to, &berlin());
        assert!(p.warnings.is_empty(), "{:?}", p.warnings);
        let [e] = p.events.as_slice() else {
            panic!("{p:?}")
        };
        assert_eq!(e.uid, "a1");
        assert_eq!(e.instance, 0);
        assert_eq!(e.start_at, at(2026, 12, 17, 9, 30));
        assert_eq!(e.end_at, at(2026, 12, 17, 10, 30));
        assert_eq!(e.tz, "Europe/Berlin");
        assert!(!e.all_day);
        assert_eq!(e.summary, "Jour fixe, Einkauf");
        assert_eq!(e.location, "Raum 3; 2. OG");
        assert_eq!(e.description, "Erste Zeile\nzweite Zeile");
        let people: Vec<(&str, &str)> = e
            .attendees
            .iter()
            .map(|a| (a.name.as_str(), a.email.as_str()))
            .collect();
        assert_eq!(
            people,
            [
                ("Anna Berger", "anna.berger@example.org"),
                ("Sepp Huber", "sepp@example.org"),
                ("", "ohne.name@example.org")
            ]
        );
    }

    #[test]
    fn all_day_utc_floating_and_duration() {
        let text = cal(
            "BEGIN:VEVENT\r\nUID:d\r\nDTSTART;VALUE=DATE:20261224\r\nDTEND;VALUE=DATE:20261227\r\nSUMMARY:Feiertage\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:u\r\nDTSTART:20261217T080000Z\r\nDURATION:PT1H30M\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:f\r\nDTSTART:20261218T140000\r\nEND:VEVENT\r\n",
        );
        let (from, to) = year();
        let p = parse(&text, from, to, &berlin());
        let by = |uid: &str| p.events.iter().find(|e| e.uid == uid).unwrap();
        assert!(by("d").all_day);
        assert_eq!(by("d").start_at, at(2026, 12, 24, 0, 0));
        assert_eq!(by("d").end_at, at(2026, 12, 27, 0, 0));
        assert_eq!(by("u").start_at, at(2026, 12, 17, 9, 0));
        assert_eq!(by("u").end_at, at(2026, 12, 17, 10, 30));
        assert_eq!(by("u").tz, "UTC");
        // Ohne Zone: lokale Zeit; ohne Ende: ohne Dauer.
        assert_eq!(by("f").start_at, at(2026, 12, 18, 14, 0));
        assert_eq!(by("f").end_at, by("f").start_at);
    }

    #[test]
    fn weekly_series_keeps_local_time_across_dst_with_exdate_and_overrides() {
        // Montags und mittwochs 9:00, 8 Termine ab Mo 23.3.2026 (Sommerzeit ab 29.3.).
        let text = cal(
            "BEGIN:VEVENT\r\nUID:w\r\nDTSTART;TZID=Europe/Berlin:20260323T090000\r\nDTEND;TZID=Europe/Berlin:20260323T093000\r\n\
             RRULE:FREQ=WEEKLY;BYDAY=MO,WE;COUNT=8\r\nEXDATE;TZID=Europe/Berlin:20260401T090000\r\nSUMMARY:Daily\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:w\r\nRECURRENCE-ID;TZID=Europe/Berlin:20260330T090000\r\n\
             DTSTART;TZID=Europe/Berlin:20260330T110000\r\nDTEND;TZID=Europe/Berlin:20260330T120000\r\nSUMMARY:Daily (verschoben)\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:w\r\nRECURRENCE-ID:20260406T070000Z\r\nDTSTART:20260406T070000Z\r\nSTATUS:CANCELLED\r\nEND:VEVENT\r\n",
        );
        let (from, to) = year();
        let p = parse(&text, from, to, &berlin());
        assert_eq!(
            starts(&p),
            [
                at(2026, 3, 23, 9, 0),
                at(2026, 3, 25, 9, 0),
                at(2026, 3, 30, 11, 0), // verschoben
                // 1.4. per EXDATE entfallen, 6.4. abgesagt
                at(2026, 4, 8, 9, 0),
                at(2026, 4, 13, 9, 0),
                // COUNT zählt Gestrichene und Abgesagte mit (RFC 5545): der 8. Termin ist der 15.4.
                at(2026, 4, 15, 9, 0),
            ]
        );
        let moved = &p.events[2];
        assert_eq!(moved.summary, "Daily (verschoben)");
        // Schlüssel bleibt der ursprüngliche Beginn.
        assert_eq!(moved.instance, at(2026, 3, 30, 9, 0));
        assert_eq!(moved.end_at - moved.start_at, 3_600_000);
        assert_eq!(p.events[0].end_at - p.events[0].start_at, 30 * 60_000);
    }

    #[test]
    fn monthly_and_yearly_rules() {
        let text = cal(
            // Letzter Freitag im Monat, bis Ende Mai (UNTIL in UTC, einschließlich).
            "BEGIN:VEVENT\r\nUID:lf\r\nDTSTART;TZID=Europe/Berlin:20260130T150000\r\nRRULE:FREQ=MONTHLY;BYDAY=-1FR;UNTIL=20260529T130000Z\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:m31\r\nDTSTART;TZID=Europe/Berlin:20260131T080000\r\nRRULE:FREQ=MONTHLY;COUNT=4\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:lwd\r\nDTSTART;TZID=Europe/Berlin:20260130T080000\r\nRRULE:FREQ=MONTHLY;INTERVAL=2;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1;COUNT=3\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:y\r\nDTSTART;VALUE=DATE:20260329\r\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\r\nEND:VEVENT\r\n",
        );
        let (from, to) = year();
        let p = parse(&text, from, to, &berlin());
        let of = |uid: &str| -> Vec<i64> {
            p.events
                .iter()
                .filter(|e| e.uid == uid)
                .map(|e| e.start_at)
                .collect()
        };
        assert_eq!(
            of("lf"),
            [
                at(2026, 1, 30, 15, 0),
                at(2026, 2, 27, 15, 0),
                at(2026, 3, 27, 15, 0),
                at(2026, 4, 24, 15, 0),
                at(2026, 5, 29, 15, 0),
            ]
        );
        // Der 31. fehlt in kurzen Monaten (RFC 5545: ungültige Tage entfallen).
        assert_eq!(
            of("m31"),
            [
                at(2026, 1, 31, 8, 0),
                at(2026, 3, 31, 8, 0),
                at(2026, 5, 31, 8, 0),
                at(2026, 7, 31, 8, 0),
            ]
        );
        // Letzter Werktag jedes zweiten Monats.
        assert_eq!(
            of("lwd"),
            [
                at(2026, 1, 30, 8, 0),
                at(2026, 3, 31, 8, 0),
                at(2026, 5, 29, 8, 0)
            ]
        );
        // Letzter Sonntag im März, ganztägig, im Fenster bis Ende 2027.
        assert_eq!(of("y"), [at(2026, 3, 29, 0, 0), at(2027, 3, 28, 0, 0)]);
        assert!(p
            .events
            .iter()
            .filter(|e| e.uid == "y")
            .all(|e| e.instance != 0));
    }

    #[test]
    fn windows_zone_names_and_unknown_zones() {
        let text = cal(
            "BEGIN:VEVENT\r\nUID:o\r\nDTSTART;TZID=W. Europe Standard Time:20260701T100000\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:o2\r\nDTSTART;TZID=\"(UTC+01:00) Amsterdam, Berlin, Bern, Rom, Stockholm, Wien\":20260701T110000\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:o3\r\nDTSTART;TZID=/mozilla.org/20050126_1/Europe/Berlin:20260701T120000\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:x\r\nDTSTART;TZID=Mars Standard Time:20260701T130000\r\nEND:VEVENT\r\n",
        );
        let (from, to) = year();
        let p = parse(&text, from, to, &TimeZone::get("America/New_York").unwrap());
        let by = |uid: &str| p.events.iter().find(|e| e.uid == uid).unwrap().start_at;
        assert_eq!(by("o"), at(2026, 7, 1, 10, 0));
        assert_eq!(by("o2"), at(2026, 7, 1, 11, 0));
        assert_eq!(by("o3"), at(2026, 7, 1, 12, 0));
        // Unbekannt: als lokale Zeit (hier New York) und mit Hinweis.
        let ny = jiff::civil::date(2026, 7, 1)
            .at(13, 0, 0, 0)
            .in_tz("America/New_York")
            .unwrap()
            .timestamp()
            .as_millisecond();
        assert_eq!(by("x"), ny);
        assert_eq!(p.warnings.len(), 1);
        assert!(
            p.warnings[0].contains("Mars Standard Time"),
            "{:?}",
            p.warnings
        );
    }

    #[test]
    fn window_cancelled_and_unsupported_rules() {
        let text = cal(
            "BEGIN:VEVENT\r\nUID:old\r\nDTSTART:20200101T100000Z\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:c\r\nDTSTART:20260601T100000Z\r\nSTATUS:CANCELLED\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:h\r\nDTSTART:20260601T100000Z\r\nRRULE:FREQ=HOURLY;COUNT=5\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:d\r\nDTSTART:20200101T100000Z\r\nRRULE:FREQ=DAILY\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nSUMMARY:ohne UID\r\nDTSTART:20260601T100000Z\r\nEND:VEVENT\r\n",
        );
        let from = at(2026, 6, 1, 0, 0);
        let to = at(2026, 6, 4, 0, 0);
        let p = parse(&text, from, to, &berlin());
        let uids: Vec<&str> = p.events.iter().map(|e| e.uid.as_str()).collect();
        // Tägliche Serie seit 2020: nur die drei Tage im Fenster; stündlich: nur der erste Termin.
        assert_eq!(uids, ["d", "h", "d", "d"]);
        assert_eq!(p.warnings.len(), 1, "{:?}", p.warnings);
    }

    #[test]
    fn durations_parse() {
        assert_eq!(parse_duration("PT1H30M"), Some(5_400_000));
        assert_eq!(parse_duration("P1W"), Some(7 * DAY_MS));
        assert_eq!(parse_duration("P1DT2H"), Some(DAY_MS + 7_200_000));
        assert_eq!(parse_duration("-PT15M"), Some(-900_000));
        assert_eq!(parse_duration("PT"), Some(0));
        assert_eq!(parse_duration("1H"), None);
        assert_eq!(parse_duration("PT5"), None);
    }
}
