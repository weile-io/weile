//! Geräte im lokalen Netz finden (mDNS/DNS-SD).
//!
//! Dieses Gerät macht sich unter [`SERVICE`] bekannt und sammelt die Ankündigungen der anderen.
//! Instanzname ist die Gerätekennung; das TXT-Feld enthält `v` (Fassung, 1), `d` (Gerätekennung),
//! `n` (Gerätename), `l` ([`library_hash`]) und `e` (Umgebung: `prod`, `test` oder `dev`). Der
//! Rechnername in der Ankündigung ist aus der Gerätekennung abgeleitet: Er verrät nichts, was dort
//! nicht ohnehin steht, und kommt dem Namen, den das System selbst per mDNS vergibt, nicht in die
//! Quere.
//!
//! **Nichts davon ist geprüft.** Jeder im Netz kann beliebige Ankündigungen schicken. Sie taugen
//! nur als Hinweis „unter dieser Adresse versuchen“ und für die Anzeige; Vertrauen entsteht allein
//! durch TLS und Kopplung. Deshalb sind alle Größen begrenzt: Einträge, Adressen je Eintrag und
//! je Gerät, Länge des Namens und die Häufigkeit neuer Listen.
//!
//! **Mehrere Einträge zu einer Kennung** (Fälschung, umbenannte Ankündigung nach einem Neustart)
//! werden zusammengelegt: Von jedem kommen reihum Adressen dazu, vom ältesten zuerst. Sind es zu
//! viele, bleiben die schon bekannten, solange sie noch gemeldet werden. Das hilft gegen Zufall und
//! einfache Störer, nicht gegen einen Angreifer: Der kann schon vor dem echten Gerät da sein oder
//! dessen Einträge überschreiben und so dessen Adressen verdrängen. Mehr als das Finden verhindert
//! er damit nicht; welche Adresse stimmt, zeigt der Handshake.
//!
//! Ohne mDNS (Port 5353 belegt, Multicast gesperrt) scheitert [`Discovery::start`]; verbinden geht
//! dann mit einer von Hand eingegebenen Adresse.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mdns_sd::{
    DaemonStatus, Receiver, RecvTimeoutError, ResolvedService, ServiceDaemon, ServiceEvent,
    ServiceInfo,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::sync::watch;
use weile_core::tr;

use crate::hello::{clean_name, valid_device_id};
use crate::{Result, SyncError};

/// Diensttyp der Ankündigung.
pub const SERVICE: &str = "_weile-sync._tcp.local.";
/// Fassung der TXT-Felder (`v`); andere werden übergangen.
const TXT_VERSION: &str = "1";
/// Höchstlänge (Byte) eines TXT-Werts mit einbuchstabigem Schlüssel (`x=` zählt mit, zusammen 255).
const MAX_TXT_VALUE: usize = 253;
/// Höchstlänge (Byte) eines DNS-Namensteils; die Gerätekennung ist einer.
const MAX_LABEL: usize = 63;
/// Höchstens so viele Geräte in der Liste.
const MAX_FOUND: usize = 50;
/// Höchstens so viele gemerkte Einträge. Mehr als [`MAX_FOUND`], damit nachrückt, wer bei voller
/// Liste keinen Platz hatte.
const MAX_ENTRIES: usize = 200;
/// Höchstens so viele Adressen je Eintrag und je Gerät. Jede kostet beim Verbinden einen Versuch.
const MAX_ENTRY_ADDRS: usize = 8;
const MAX_ADDRS: usize = 16;
/// So lange werden Ereignisse gesammelt, bevor es eine neue Liste gibt.
const GATHER: Duration = Duration::from_millis(200);
/// Der Dienst hat das Abonnement beendet (Flut von Ereignissen): Pause vor dem nächsten.
const BROWSE_AGAIN: Duration = Duration::from_secs(1);
/// So lange wartet `start` auf die Auskunft und `stop` auf jeden seiner Schritte.
const STEP: Duration = Duration::from_millis(500);
/// Ist die Warteschlange des Dienstes voll: so oft und in diesem Abstand erneut.
const QUEUE_TRIES: u32 = 5;
const QUEUE_PAUSE: Duration = Duration::from_millis(20);
/// Der Abschied geht zweimal raus, das zweite Mal nach 120 ms (Vorgabe von `mdns-sd`).
const GOODBYE_AGAIN: Duration = Duration::from_millis(150);

/// Was dieses Gerät im Netz über sich bekannt gibt.
#[derive(Debug, Clone)]
pub struct Announce {
    pub device_id: String,
    pub name: String,
    pub library_id: String,
    /// Port des Knotens (`Running::addr`).
    pub port: u16,
    /// `prod`, `test` oder `dev`; nur Geräte derselben Umgebung finden sich.
    pub env: &'static str,
}

/// Ein Gerät, das sich im Netz bekannt macht. Ungeprüft, siehe Moduldoku.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Found {
    pub device_id: String,
    pub name: String,
    /// Zum Vergleich mit [`library_hash`] der eigenen Bibliothek.
    pub library_hash: String,
    /// Private IPv4 zuerst, dann übrige IPv4, dann IPv6; nie leer.
    pub addrs: Vec<SocketAddr>,
}

/// Kurzform der Bibliothekskennung für die Ankündigung: Geräte mit derselben Bibliothek erkennen
/// sich, die Kennung selbst steht nicht im Netz.
pub fn library_hash(library_id: &str) -> String {
    short_hash("weile-library-mdns", library_id)
}

/// Erste 16 Hexzeichen von SHA-256 über Zweck und Wert.
fn short_hash(purpose: &str, value: &str) -> String {
    let mut h = Sha256::new();
    h.update(purpose);
    h.update(value);
    h.finalize()[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Rechnername in der Ankündigung.
fn host_name(device_id: &str) -> String {
    format!("weile-{}.local.", short_hash("weile-host-mdns", device_id))
}

fn service_info(a: &Announce) -> Result<ServiceInfo> {
    if !valid_device_id(&a.device_id) || a.device_id.len() > MAX_LABEL {
        return Err(unavailable(tr!(
            "ungültige Gerätekennung",
            "invalid device ID"
        )));
    }
    let mut name = clean_name(&a.name);
    // 64 Zeichen können mehr Byte sein, als ein TXT-Feld fasst.
    name.truncate(name.floor_char_boundary(MAX_TXT_VALUE));
    let hash = library_hash(&a.library_id);
    let txt = [
        ("v", TXT_VERSION),
        ("d", &a.device_id),
        ("n", &name),
        ("l", &hash),
        ("e", a.env),
    ];
    let host = host_name(&a.device_id);
    ServiceInfo::new(SERVICE, &a.device_id, &host, "", a.port, &txt[..])
        .map(ServiceInfo::enable_addr_auto)
        .map_err(unavailable)
}

fn unavailable(e: impl std::fmt::Display) -> SyncError {
    SyncError::Io(std::io::Error::other(tr!(
        "Geräte lassen sich hier nicht automatisch finden, bitte die Adresse von Hand eingeben ({e})",
        "Devices cannot be found automatically here, please enter the address by hand ({e})"
    )))
}

/// Reihenfolge der Adressen: private IPv4, übrige IPv4, IPv6. `None`: führt nie zu einem anderen
/// Gerät. Link-lokale IPv6-Adressen brauchten dazu die Netzkarte; die Zahl gilt nur auf dem
/// eigenen Rechner.
fn rank(ip: IpAddr) -> Option<u8> {
    if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
        return None;
    }
    match ip {
        IpAddr::V4(a) if a.is_link_local() || a == Ipv4Addr::BROADCAST => None,
        IpAddr::V4(a) if a.is_private() => Some(0),
        IpAddr::V4(_) => Some(1),
        IpAddr::V6(a) if a.is_unicast_link_local() => None,
        IpAddr::V6(_) => Some(2),
    }
}

/// Prüft die Angaben eines Eintrags. `None`: das eigene Gerät, eine andere Umgebung oder Fassung,
/// unbrauchbare Angaben oder keine brauchbare Adresse. Gekürzt wird erst in [`Entries::set`]; bis
/// dahin bleiben gleichrangige Adressen in ihrer Reihenfolge.
fn parse(
    txt: &BTreeMap<String, String>,
    addrs: &[IpAddr],
    port: u16,
    own: &Announce,
) -> Option<Found> {
    let get = |key: &str| txt.get(key).map(String::as_str);
    if get("v") != Some(TXT_VERSION) || get("e") != Some(own.env) || port == 0 {
        return None;
    }
    let device_id = get("d").filter(|d| valid_device_id(d) && *d != own.device_id)?;
    let hex = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    let library_hash = get("l").filter(|l| l.len() == 16 && l.bytes().all(hex))?;
    let mut seen = HashSet::new();
    let mut addrs: Vec<(u8, IpAddr)> = addrs
        .iter()
        .map(IpAddr::to_canonical)
        .filter_map(|ip| Some((rank(ip)?, ip)))
        .filter(|(_, ip)| seen.insert(*ip))
        .collect();
    addrs.sort_by_key(|(rank, _)| *rank);
    if addrs.is_empty() {
        return None;
    }
    Some(Found {
        device_id: device_id.into(),
        name: clean_name(get("n").unwrap_or_default()),
        library_hash: library_hash.into(),
        addrs: addrs
            .into_iter()
            .map(|(_, ip)| SocketAddr::new(ip, port))
            .collect(),
    })
}

/// [`parse`] für einen Eintrag, wie ihn `mdns-sd` liefert.
fn parse_resolved(s: &ResolvedService, own: &Announce) -> Option<Found> {
    let txt = ["v", "d", "n", "l", "e"]
        .iter()
        .filter_map(|k| Some((k.to_string(), s.get_property_val_str(k)?.to_string())))
        .collect();
    let addrs: Vec<IpAddr> = s.addresses.iter().map(|a| a.to_ip_addr()).collect();
    parse(&txt, &addrs, s.port, own)
}

/// Bekannte Einträge in der Reihenfolge ihres Erscheinens, je Instanzname einer. Auch die
/// Adressen eines Eintrags stehen so, die am längsten bekannten zuerst; sortiert ist erst
/// [`Entries::list`].
#[derive(Default)]
struct Entries(Vec<(String, Found)>);

impl Entries {
    /// Übernimmt ein Ereignis.
    fn apply(&mut self, event: ServiceEvent, own: &Announce) {
        match event {
            ServiceEvent::ServiceResolved(s) => self.set(&s.fullname, parse_resolved(&s, own)),
            ServiceEvent::ServiceRemoved(_, instance) => self.set(&instance, None),
            _ => {}
        }
    }

    /// Neuer Stand eines Eintrags; `None` = weg oder unbrauchbar. Ist alles voll, zählt ein neuer
    /// nicht: Sonst verdrängte eine Flut die Geräte, die schon da sind.
    fn set(&mut self, instance: &str, found: Option<Found>) {
        let at = self.0.iter().position(|(i, _)| i == instance);
        let found = found.map(|mut f| {
            let known = at.map(|at| &self.0[at].1.addrs[..]).unwrap_or_default();
            // Bekannte in ihrer Reihenfolge nach vorn (stabil sortiert); der Port darf neu sein.
            f.addrs.sort_by_key(|a| {
                let at = known.iter().position(|k| k.ip() == a.ip());
                at.unwrap_or(known.len())
            });
            f.addrs.truncate(MAX_ENTRY_ADDRS);
            f
        });
        match (at, found) {
            (Some(at), Some(f)) => self.0[at].1 = f,
            (Some(at), None) => {
                self.0.remove(at);
            }
            (None, Some(f)) if self.0.len() < MAX_ENTRIES => self.0.push((instance.into(), f)),
            (None, _) => {}
        }
    }

    /// Liste für die Anzeige: je Gerätekennung ein Eintrag, nach Name sortiert.
    fn list(&self) -> Vec<Found> {
        let mut order: Vec<&str> = Vec::new();
        let mut by_id: HashMap<&str, Vec<&Found>> = HashMap::new();
        for (_, f) in &self.0 {
            let same = by_id.entry(&f.device_id).or_default();
            if same.is_empty() {
                order.push(&f.device_id);
            }
            same.push(f);
        }
        order.truncate(MAX_FOUND);
        let mut list: Vec<Found> = order.iter().map(|id| merge(&by_id[id])).collect();
        list.sort_by_cached_key(|f| (f.name.to_lowercase(), f.device_id.clone()));
        list
    }
}

/// Legt die Einträge einer Kennung zusammen (siehe Moduldoku); der älteste gibt den Namen. Das
/// Ergebnis ist sortiert, damit dieselben Angaben dieselbe Liste ergeben.
fn merge(same: &[&Found]) -> Found {
    let mut addrs = Vec::new();
    for turn in 0..MAX_ENTRY_ADDRS {
        for a in same.iter().filter_map(|f| f.addrs.get(turn)) {
            if addrs.len() < MAX_ADDRS && !addrs.contains(a) {
                addrs.push(*a);
            }
        }
    }
    addrs.sort_by_key(|a| (rank(a.ip()), *a));
    Found {
        addrs,
        ..same[0].clone()
    }
}

/// Nächster Schritt von [`follow`].
enum Next {
    Event(ServiceEvent),
    /// Bis zur Frist kam nichts.
    Quiet,
    /// Das Abonnement beginnt von vorn; bekannte Einträge kommen noch einmal.
    Again,
    End,
}

/// Macht aus Ereignissen Listen, höchstens eine je `gather`. `next` wartet bis zur Frist, ohne
/// Frist beliebig lange.
fn follow(
    own: &Announce,
    gather: Duration,
    list: &watch::Sender<Vec<Found>>,
    mut next: impl FnMut(Option<Instant>) -> Next,
) {
    let mut entries = Entries::default();
    // Seit einer Änderung gesetzt: Dann ist die nächste Liste fällig.
    let mut due: Option<Instant> = None;
    loop {
        let mut quiet = false;
        match next(due) {
            Next::Event(e) => entries.apply(e, own),
            Next::Again => {
                // Den bekannten Einträgen Zeit lassen, sonst ginge eine leere Liste raus.
                entries = Entries::default();
                due = Some(Instant::now() + gather);
                continue;
            }
            Next::Quiet => quiet = true,
            Next::End => break,
        }
        match due {
            None => due = Some(Instant::now() + gather),
            Some(at) if quiet || Instant::now() >= at => {
                due = None;
                let news = entries.list();
                list.send_if_modified(|l| {
                    let changed = *l != news;
                    *l = news;
                    changed
                });
            }
            Some(_) => {}
        }
    }
    list.send_modify(Vec::clear);
}

/// Nächstes Ereignis des Abonnements `rx`. Bricht `mdns-sd` es ab (Flut von Ereignissen), beginnt
/// nach einer Pause ein neues; endet der Dienst selbst, ist Schluss.
fn next_event(
    daemon: &ServiceDaemon,
    rx: &mut Receiver<ServiceEvent>,
    deadline: Option<Instant>,
) -> Next {
    let r = match deadline {
        Some(at) => rx.recv_deadline(at),
        None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
    };
    match r {
        Ok(ServiceEvent::SearchStopped(_)) => Next::End,
        Ok(e) => Next::Event(e),
        Err(RecvTimeoutError::Timeout) => Next::Quiet,
        Err(RecvTimeoutError::Disconnected) => {
            std::thread::sleep(BROWSE_AGAIN);
            match insist(u32::MAX, BROWSE_AGAIN, || daemon.browse(SERVICE)) {
                Some(new) => {
                    *rx = new;
                    Next::Again
                }
                None => Next::End,
            }
        }
    }
}

/// Fehler, wenn mDNS auf diesem Rechner nicht geht, siehe [`multicast_problem`].
fn check_multicast(daemon: &ServiceDaemon) -> Result<()> {
    let status = daemon.status().map_err(unavailable)?;
    let Ok(DaemonStatus::Running(state)) = status.recv_timeout(STEP) else {
        return Ok(());
    };
    let memberships: Vec<_> = state
        .enabled_intfs()
        .iter()
        .flat_map(|i| [i.ipv4(), i.ipv6()])
        .flatten()
        .map(|m| (m.addrs(), m.join_error()))
        .collect();
    match multicast_problem(state.ipv4_socket().bind_error(), &memberships) {
        Some(e) => Err(unavailable(e)),
        None => Ok(()),
    }
}

/// Warum sich hier niemand finden lässt: IPv4 ging nicht auf (`ipv4`), oder der Beitritt zur
/// Multicast-Gruppe scheiterte auf jeder Netzkarte. Die anderen findet man fast immer über IPv4:
/// Hat eine Karte eine solche Adresse, zählt nur IPv4, sonst IPv6.
/// `memberships`: Adressen einer Karte (nur IPv4 oder nur IPv6) und der Fehler beim Beitritt. Die Schleife zählt nicht, dort
/// gelingt er immer; gibt es nur sie, ist noch kein Netz da, und das ist kein Fehler (`mdns-sd`
/// sieht alle 5 s nach neuen Karten).
fn multicast_problem<'a>(
    ipv4: Option<&'a str>,
    memberships: &[(&[IpAddr], Option<&'a str>)],
) -> Option<&'a str> {
    let real = |v4: bool| {
        memberships
            .iter()
            .filter(move |(addrs, _)| {
                addrs.iter().any(|a| a.is_ipv4() == v4) && !addrs.iter().all(IpAddr::is_loopback)
            })
            .map(|(_, error)| *error)
    };
    let mut cards = real(real(true).next().is_some());
    ipv4.or_else(|| {
        let first = cards.next()??;
        cards.all(|e| e.is_some()).then_some(first)
    })
}

/// Ruft `call`, bis es gelingt, höchstens `tries`-mal: Die Warteschlange des Dienstes kann kurz
/// voll sein. Ist er beendet, hilft Warten nicht.
fn insist<T>(
    tries: u32,
    pause: Duration,
    mut call: impl FnMut() -> mdns_sd::Result<T>,
) -> Option<T> {
    for _ in 0..tries {
        match call() {
            Ok(v) => return Some(v),
            Err(mdns_sd::Error::DaemonShutdown) => return None,
            Err(_) => std::thread::sleep(pause),
        }
    }
    None
}

/// Der Dienst von `mdns-sd`. Er endet nicht von selbst, wenn niemand ihn mehr benutzt; beim
/// Fallenlassen verabschiedet er sich, und damit endet auch der Thread, der ihm zuhört.
struct Daemon(ServiceDaemon);

impl Daemon {
    /// `None`, wenn der Dienst schon beendet ist.
    fn shutdown(&self) -> Option<Receiver<DaemonStatus>> {
        insist(QUEUE_TRIES, QUEUE_PAUSE, || self.0.shutdown())
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

/// Macht dieses Gerät bekannt und sucht andere. Läuft in eigenen Threads, braucht also keine
/// Laufzeit. [`Discovery::stop`] beendet beides; beim Fallenlassen hört es ebenfalls auf, dann im
/// Hintergrund und mit nur einem Abschied.
pub struct Discovery {
    daemon: Daemon,
    fullname: String,
    found: watch::Receiver<Vec<Found>>,
    thread: JoinHandle<()>,
}

impl Discovery {
    /// Fehler, wenn mDNS hier nicht geht (Port 5353 belegt, Multicast gesperrt) oder die eigenen
    /// Angaben nicht taugen. Ohne Netzverbindung gelingt der Start; kommt eine dazu, geht es dort
    /// von selbst los.
    pub fn start(a: Announce) -> Result<Discovery> {
        let info = service_info(&a)?;
        let fullname = info.get_fullname().to_string();
        let daemon = Daemon(ServiceDaemon::new().map_err(unavailable)?);
        check_multicast(&daemon.0)?;
        let mut rx = daemon.0.browse(SERVICE).map_err(unavailable)?;
        daemon.0.register(info).map_err(unavailable)?;
        let (tx, found) = watch::channel(Vec::new());
        let d = daemon.0.clone();
        let thread = std::thread::Builder::new()
            .name("weile-discovery".into())
            .spawn(move || {
                follow(&a, GATHER, &tx, |deadline| {
                    next_event(&d, &mut rx, deadline)
                })
            })
            .map_err(unavailable)?;
        Ok(Discovery {
            daemon,
            fullname,
            found,
            thread,
        })
    }

    /// Geräte im Netz: ohne das eigene, nur dieselbe Umgebung, nach Name sortiert. Der Kanal
    /// schließt mit leerer Liste, wenn die Suche endet.
    pub fn found(&self) -> watch::Receiver<Vec<Found>> {
        self.found.clone()
    }

    /// Verabschiedet dieses Gerät aus dem Netz und beendet die Threads. Blockiert dafür kurz
    /// (gewöhnlich 0,2 s, höchstens etwa 2 s); in asynchronem Code mit `spawn_blocking` rufen.
    pub fn stop(self) {
        // Einzeln abmelden statt gleich beenden: Nur so geht der Abschied zweimal raus (im WLAN
        // gehen einzelne Multicast-Pakete leicht verloren).
        let leave = || self.daemon.0.unregister(&self.fullname);
        if let Some(done) = insist(QUEUE_TRIES, QUEUE_PAUSE, leave) {
            if done.recv_timeout(STEP).is_ok() {
                std::thread::sleep(GOODBYE_AGAIN);
            }
        }
        if let Some(done) = self.daemon.shutdown() {
            let _ = done.recv_timeout(STEP);
        }
        // Der Thread endet damit auch. Nicht mit `join` warten: Steht er gerade in der Pause von
        // `next_event`, dauerte es länger.
        let until = Instant::now() + STEP;
        while !self.thread.is_finished() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIB: &str = "0198c0de-aaaa-7bbb-8ccc-0123456789ab";

    fn announce(device_id: &str) -> Announce {
        Announce {
            device_id: device_id.into(),
            name: format!("Gerät {device_id}"),
            library_id: LIB.into(),
            port: 47333,
            env: "dev",
        }
    }

    fn txt(device_id: &str) -> BTreeMap<String, String> {
        [
            ("v", "1".to_string()),
            ("d", device_id.into()),
            ("n", format!("Gerät {device_id}")),
            ("l", library_hash(LIB)),
            ("e", "dev".into()),
        ]
        .map(|(k, v)| (k.to_string(), v))
        .into()
    }

    fn ips(list: &[&str]) -> Vec<IpAddr> {
        list.iter().map(|a| a.parse().unwrap()).collect()
    }

    fn found(txt: &BTreeMap<String, String>) -> Option<Found> {
        parse(txt, &ips(&["192.168.1.5"]), 47333, &announce("own"))
    }

    fn device(id: &str, addrs: &[&str]) -> Option<Found> {
        parse(&txt(id), &ips(addrs), 1, &announce("own"))
    }

    fn shown(f: &Found) -> Vec<String> {
        f.addrs.iter().map(|a| a.ip().to_string()).collect()
    }

    #[test]
    fn library_hash_hides_the_id() {
        let h = library_hash(LIB);
        assert_eq!(h.len(), 16);
        assert!(h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        assert!(!LIB.contains(&h) && !LIB.replace('-', "").contains(&h));
        assert_eq!(h, library_hash(LIB));
        assert_ne!(h, library_hash("andere"));
        // Fester Wert: Alle Fassungen von Weile müssen dasselbe rechnen.
        assert_eq!(library_hash("abc"), "423e397163219a2a");
    }

    #[test]
    fn only_devices_of_the_same_kind() {
        let f = found(&txt("dev-b")).unwrap();
        assert_eq!(f.device_id, "dev-b");
        assert_eq!(f.name, "Gerät dev-b");
        assert_eq!(f.library_hash, library_hash(LIB));
        assert_eq!(f.addrs, ["192.168.1.5:47333".parse().unwrap()]);

        let long = "d".repeat(129);
        for (key, value) in [
            ("d", "own"),
            ("d", ""),
            ("d", "mit Leerzeichen"),
            ("d", "umlä"),
            ("d", long.as_str()),
            ("e", "prod"),
            ("e", ""),
            ("v", "2"),
            ("v", ""),
            ("l", ""),
            ("l", LIB),
            ("l", "0123456789ABCDEF"),
        ] {
            let mut t = txt("dev-b");
            t.insert(key.into(), value.into());
            assert_eq!(found(&t), None, "{key}={value}");
        }
        for key in ["v", "d", "l", "e"] {
            let mut t = txt("dev-b");
            t.remove(key);
            assert_eq!(found(&t), None, "ohne {key}");
        }
        assert_eq!(
            parse(&txt("dev-b"), &ips(&["192.168.1.5"]), 0, &announce("own")),
            None
        );
    }

    #[test]
    fn names_are_cleaned() {
        let mut t = txt("dev-b");
        t.insert("n".into(), "Bü\u{202E}ro\n\u{200B}".into());
        assert_eq!(found(&t).unwrap().name, "Büro");
        t.insert("n".into(), "x".repeat(200));
        assert_eq!(found(&t).unwrap().name.len(), 64);
        t.remove("n");
        assert_eq!(found(&t).unwrap().name, "?");
    }

    #[test]
    fn addresses_are_filtered_and_ordered() {
        let mut e = Entries::default();
        let f = device(
            "dev-b",
            &[
                "fe80::1",
                "2001:db8::1",
                "fd00::1",
                "127.0.0.1",
                "::1",
                "100.64.0.3",
                "169.254.7.7",
                "192.168.1.5",
                "0.0.0.0",
                "::",
                "224.0.0.251",
                "255.255.255.255",
                "ff02::fb",
                "::ffff:127.0.0.1",
                "::ffff:10.0.0.9",
                "10.0.0.2",
                "10.0.0.2",
                "172.17.0.1",
            ],
        );
        e.set("b", f);
        assert_eq!(
            shown(&e.list()[0]),
            [
                "10.0.0.2",
                "10.0.0.9",
                "172.17.0.1",
                "192.168.1.5",
                "100.64.0.3",
                "2001:db8::1",
                "fd00::1",
            ]
        );
        assert_eq!(device("dev-b", &["127.0.0.1", "fe80::1"]), None);
        assert_eq!(device("dev-b", &[]), None);
        let many: Vec<String> = (1..=250).map(|i| format!("10.0.0.{i}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        e.set("b", device("dev-b", &many));
        assert_eq!(e.list()[0].addrs.len(), MAX_ENTRY_ADDRS);
    }

    /// Was dieses Gerät ankündigt, lesen die anderen richtig; der Rechnername verrät nichts.
    #[test]
    fn announcement_is_readable_by_others() {
        let mut a = announce("0198c0de-1111-7222-8333-444455556666");
        // Der längste Name in Byte: passt nicht ganz in ein TXT-Feld.
        a.name = "🖥".repeat(100);
        let info = service_info(&a).unwrap();
        assert!(info.is_addr_auto());
        assert_eq!(info.get_fullname(), format!("{}.{SERVICE}", a.device_id));
        let host = info.get_hostname().to_string();
        assert!(
            host.starts_with("weile-") && host.ends_with(".local."),
            "{host}"
        );
        assert!(host.is_ascii() && host.len() < MAX_LABEL, "{host}");

        let mut info = info.as_resolved_service();
        info.addresses = ips(&["10.0.0.2", "fe80::1"])
            .into_iter()
            .map(Into::into)
            .collect();
        let mut e = Entries::default();
        e.apply(
            ServiceEvent::ServiceResolved(Box::new(info.clone())),
            &announce("own"),
        );
        let list = e.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].device_id, a.device_id);
        assert_eq!(list[0].library_hash, library_hash(LIB));
        assert_eq!(list[0].addrs, ["10.0.0.2:47333".parse().unwrap()]);
        let n = list[0].name.chars().count();
        assert!(
            (60..=64).contains(&n) && a.name.starts_with(&list[0].name),
            "{n}"
        );

        // Sich selbst zeigt das Gerät nicht.
        let mut own = Entries::default();
        own.apply(ServiceEvent::ServiceResolved(Box::new(info.clone())), &a);
        assert!(own.list().is_empty());

        // Neuer Port, dann keine brauchbare Adresse mehr, dann Abschied.
        info.port = 5;
        e.apply(
            ServiceEvent::ServiceResolved(Box::new(info.clone())),
            &announce("own"),
        );
        assert_eq!(e.list()[0].addrs, ["10.0.0.2:5".parse().unwrap()]);
        let gone = ServiceEvent::ServiceRemoved(SERVICE.into(), info.fullname.clone());
        let mut left = Entries(e.0.clone());
        left.apply(gone, &announce("own"));
        assert!(left.list().is_empty());
        info.addresses.clear();
        e.apply(
            ServiceEvent::ServiceResolved(Box::new(info)),
            &announce("own"),
        );
        assert!(e.list().is_empty());
    }

    #[test]
    fn unusable_own_data_is_an_error() {
        for id in ["", "mit Leerzeichen", &"d".repeat(64)] {
            assert!(service_info(&announce(id)).is_err(), "{id}");
        }
        assert!(service_info(&announce(&"d".repeat(63))).is_ok());
    }

    #[test]
    fn list_is_sorted_by_name() {
        let mut e = Entries::default();
        for (id, name) in [
            ("1", "beta"),
            ("2", "Alpha"),
            ("3", "alpha"),
            ("4", "Gamma"),
        ] {
            let mut f = device(id, &["10.0.0.1"]).unwrap();
            f.name = name.into();
            e.set(id, Some(f));
        }
        let ids: Vec<String> = e.list().into_iter().map(|f| f.device_id).collect();
        assert_eq!(ids, ["2", "3", "1", "4"]);
    }

    /// Mehrere Einträge mit derselben Kennung: Keiner verdrängt die Adressen der anderen.
    #[test]
    fn same_device_id_is_merged() {
        let mut e = Entries::default();
        e.set("echt", device("dev-b", &["192.168.1.5", "fd00::5"]));
        let mut lie = device("dev-b", &["10.6.6.1", "10.6.6.2", "192.168.1.5"]).unwrap();
        lie.name = "Falsch".into();
        e.set("falsch", Some(lie));
        let list = e.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Gerät dev-b");
        assert_eq!(
            shown(&list[0]),
            ["10.6.6.1", "10.6.6.2", "192.168.1.5", "fd00::5"]
        );

        // Auch eine Flut falscher Einträge nicht.
        for i in 0..100 {
            let many: Vec<String> = (0..8).map(|j| format!("10.{i}.0.{j}")).collect();
            let many: Vec<&str> = many.iter().map(String::as_str).collect();
            e.set(&format!("falsch {i}"), device("dev-b", &many));
        }
        let list = e.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].addrs.len(), MAX_ADDRS);
        assert!(shown(&list[0]).contains(&"192.168.1.5".to_string()));

        // Der echte Eintrag geht: Die übrigen bleiben.
        e.set("echt", None);
        assert_eq!(e.list()[0].name, "Falsch");
    }

    /// Wer für den Rechnernamen des echten Geräts weitere Adressen meldet, verdrängt die nicht, die
    /// schon bekannt ist und weiter gemeldet wird, auch nicht mit kleineren.
    #[test]
    fn known_addresses_stay() {
        let forged: Vec<String> = (1..=8).map(|i| format!("10.6.6.{i}")).collect();
        let mut both: Vec<&str> = forged.iter().map(String::as_str).collect();
        both.push("192.168.1.5");
        both.push("fd00::5");
        let mut e = Entries::default();
        e.set("echt", device("dev-b", &["fd00::5", "192.168.1.5"]));
        e.set("echt", device("dev-b", &both));
        let left = shown(&e.list()[0]);
        assert_eq!(left.len(), MAX_ENTRY_ADDRS);
        assert!(left.contains(&"192.168.1.5".into()) && left.contains(&"fd00::5".into()));

        // Auch unter vielen Einträgen kommen die am längsten bekannten zuerst dran.
        for i in 0..20 {
            let more = format!("10.7.7.{i}");
            e.set(&format!("falsch {i}"), device("dev-b", &[&more]));
        }
        let left = shown(&e.list()[0]);
        assert_eq!(left.len(), MAX_ADDRS);
        assert!(left.contains(&"192.168.1.5".into()), "{left:?}");

        // Nicht mehr gemeldet: weg, die neuen rücken nach.
        both.retain(|a| *a != "192.168.1.5");
        let mut e = Entries::default();
        e.set("echt", device("dev-b", &["192.168.1.5"]));
        e.set("echt", device("dev-b", &both));
        assert!(!shown(&e.list()[0]).contains(&"192.168.1.5".into()));
        // Ein neuer Port ändert daran nichts.
        let mut e = Entries::default();
        e.set("echt", device("dev-b", &["192.168.1.5"]));
        both.push("192.168.1.5");
        e.set(
            "echt",
            parse(&txt("dev-b"), &ips(&both), 2, &announce("own")),
        );
        assert!(e.list()[0]
            .addrs
            .contains(&"192.168.1.5:2".parse().unwrap()));
    }

    /// Beim ersten Mal entscheidet nicht die Zahl, wer von zu vielen Adressen bleibt.
    #[test]
    fn numeric_order_does_not_decide() {
        let mut addrs = vec!["192.168.1.5".to_string()];
        addrs.extend((1..=20).map(|i| format!("10.6.6.{i}")));
        let addrs: Vec<&str> = addrs.iter().map(String::as_str).collect();
        let mut e = Entries::default();
        e.set("echt", device("dev-b", &addrs));
        assert!(shown(&e.list()[0]).contains(&"192.168.1.5".into()));
    }

    /// `mdns-sd` tritt der Gruppe auch auf der Schleife bei; das sagt nichts über das Netz.
    #[test]
    fn multicast_needs_a_real_card() {
        let (lo4, lo6) = (ips(&["127.0.0.1"]), ips(&["::1"]));
        let (lan, vpn) = (ips(&["192.168.1.5"]), ips(&["10.8.0.2", "10.8.0.3"]));
        let no = Some("no buffer space");
        assert_eq!(multicast_problem(None, &[]), None);
        assert_eq!(multicast_problem(None, &[(&lo4, None), (&lo6, None)]), None);
        assert_eq!(multicast_problem(None, &[(&lo4, no)]), None);
        assert_eq!(multicast_problem(None, &[(&lo4, None), (&lan, None)]), None);
        assert_eq!(multicast_problem(None, &[(&lan, no), (&vpn, None)]), None);
        assert_eq!(
            multicast_problem(None, &[(&lo4, None), (&lan, no), (&vpn, no)]),
            no
        );
        // Ohne IPv4 fände sich fast niemand, auch wenn IPv6 geht.
        let used = Some("address in use");
        assert_eq!(multicast_problem(used, &[(&ips(&["fd00::5"]), None)]), used);
        assert_eq!(multicast_problem(used, &[]), used);
        // Dasselbe, wenn es für IPv4 auf keiner Karte geht.
        let v6 = ips(&["fe80::5"]);
        assert_eq!(multicast_problem(None, &[(&v6, None), (&lan, no)]), no);
        assert_eq!(
            multicast_problem(None, &[(&lan, None), (&vpn, no), (&v6, no)]),
            None
        );
        // Nur IPv6 (IPv4 höchstens auf der Schleife): kein Fehler, solange das geht.
        assert_eq!(multicast_problem(None, &[(&lo4, None), (&v6, None)]), None);
        assert_eq!(multicast_problem(None, &[(&lo4, None), (&v6, no)]), no);
    }

    /// Eine volle Warteschlange ist kein Ende; ein beendeter Dienst schon.
    #[test]
    fn full_queue_is_retried() {
        use mdns_sd::Error;
        let run = |tries, answers: Vec<mdns_sd::Result<u8>>| {
            let mut answers = answers.into_iter();
            let mut calls = 0;
            let r = insist(tries, Duration::ZERO, || {
                calls += 1;
                answers.next().unwrap_or(Err(Error::Again))
            });
            (r, calls)
        };
        assert_eq!(run(5, vec![Ok(1)]), (Some(1), 1));
        assert_eq!(
            run(5, vec![Err(Error::Again), Err(Error::Again), Ok(1)]),
            (Some(1), 3)
        );
        assert_eq!(run(5, vec![Err(Error::DaemonShutdown), Ok(1)]), (None, 1));
        assert_eq!(run(5, vec![]), (None, 5));
    }

    /// Nach einem neuen Abonnement (die Pause davor ist länger als `gather`) kommt keine leere
    /// Liste, bevor die bekannten Einträge wieder da sind.
    #[test]
    fn no_empty_list_after_subscribing_again() {
        let event = || {
            let mut info = service_info(&announce("a")).unwrap().as_resolved_service();
            info.addresses = ips(&["10.0.0.2"]).into_iter().map(Into::into).collect();
            Next::Event(ServiceEvent::ServiceResolved(Box::new(info)))
        };
        let mut steps = [
            event(),
            Next::Quiet,
            event(),
            Next::Again,
            event(),
            Next::Quiet,
            Next::End,
        ]
        .into_iter();
        let (tx, rx) = watch::channel(Vec::new());
        let mut lens = Vec::new();
        follow(&announce("own"), Duration::ZERO, &tx, |_| {
            lens.push(rx.borrow().len());
            steps.next().unwrap()
        });
        assert_eq!(lens, [0, 0, 1, 1, 1, 1, 1]);
    }

    #[test]
    fn list_is_bounded_and_refills() {
        let mut e = Entries::default();
        for i in 0..10_000 {
            e.set(&format!("i{i}"), device(&format!("d{i}"), &["10.0.0.1"]));
        }
        assert_eq!(e.0.len(), MAX_ENTRIES);
        assert_eq!(e.list().len(), MAX_FOUND);
        // Schnell kommende und gehende Einträge hinterlassen nichts.
        for i in 0..10_000 {
            e.set(&format!("i{i}"), device(&format!("d{i}"), &["10.0.0.1"]));
            e.set(&format!("i{i}"), None);
        }
        assert!(e.0.is_empty());
        assert!(e.list().is_empty());
        for i in 0..60 {
            e.set(&format!("i{i}"), device(&format!("d{i}"), &["10.0.0.1"]));
        }
        for i in 0..20 {
            e.set(&format!("i{i}"), None);
        }
        assert_eq!(e.list().len(), 40);
    }

    /// Viele Ereignisse kurz nacheinander ergeben eine Liste; ein neues Abonnement vergisst die
    /// alten Einträge, das Ende leert die Liste.
    #[test]
    fn events_are_gathered() {
        let event = |id: &str| {
            let mut info = service_info(&announce(id)).unwrap().as_resolved_service();
            info.addresses = ips(&["10.0.0.2"]).into_iter().map(Into::into).collect();
            Next::Event(ServiceEvent::ServiceResolved(Box::new(info)))
        };
        let (tx, rx) = watch::channel(Vec::new());
        // Stand der Liste bei jeder Frage nach dem nächsten Ereignis.
        let mut seen = Vec::new();
        let mut steps = vec![
            event("a"),
            event("b"),
            event("c"),
            Next::Quiet,
            Next::Again,
            event("c"),
            Next::Quiet,
            Next::End,
        ]
        .into_iter();
        let mut watched = rx.clone();
        follow(&announce("own"), GATHER * 1000, &tx, |deadline| {
            let ids: Vec<String> = rx.borrow().iter().map(|f| f.device_id.clone()).collect();
            seen.push((ids.join(","), deadline.is_some()));
            steps.next().unwrap()
        });
        let expected = [
            ("", false),
            ("", true),
            ("", true),
            ("", true),
            ("a,b,c", false),
            ("a,b,c", true),
            ("a,b,c", true),
            ("c", false),
        ];
        assert_eq!(seen, expected.map(|(l, d)| (l.to_string(), d)));
        assert!(watched.has_changed().unwrap());
        assert!(watched.borrow_and_update().is_empty());
    }

    /// Hält der Strom an Ereignissen an, gibt es trotzdem Listen (und nicht je Ereignis eine).
    #[test]
    fn endless_events_still_publish() {
        let (tx, mut rx) = watch::channel(Vec::new());
        let start = Instant::now();
        let mut published = 0;
        follow(&announce("own"), GATHER, &tx, |_| {
            if rx.has_changed().unwrap() {
                published += 1;
                if published == 3 {
                    return Next::End;
                }
            }
            // Bei jedem Ereignis ein anderes Gerät.
            let old = rx.borrow_and_update().first().map(|f| f.device_id.clone());
            let id = if old.as_deref() == Some("a") {
                "b"
            } else {
                "a"
            };
            let mut info = service_info(&announce("x")).unwrap().as_resolved_service();
            info.txt_properties = service_info(&announce(id))
                .unwrap()
                .get_properties()
                .clone();
            info.addresses = ips(&["10.0.0.2"]).into_iter().map(Into::into).collect();
            Next::Event(ServiceEvent::ServiceResolved(Box::new(info)))
        });
        assert!(start.elapsed() >= GATHER * 3);
    }

    /// Braucht Multicast: finden, Abschied beim Anhalten und beim Fallenlassen.
    #[test]
    #[ignore = "braucht Multicast"]
    fn two_daemons_find_each_other() {
        let wait = |rx: &watch::Receiver<Vec<Found>>, what: &str, f: &dyn Fn(&[Found]) -> bool| {
            let start = Instant::now();
            while !f(&rx.borrow()) {
                assert!(
                    start.elapsed() < Duration::from_secs(20),
                    "{what}: {:?}",
                    rx.borrow()
                );
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        let sees = |id: &'static str| move |l: &[Found]| l.iter().any(|f| f.device_id == id);
        let misses = |id: &'static str| move |l: &[Found]| l.iter().all(|f| f.device_id != id);
        let a = Discovery::start(announce("mdns-test-a")).unwrap();
        let b = Discovery::start(announce("mdns-test-b")).unwrap();
        let (fa, fb) = (a.found(), b.found());
        wait(&fa, "A sieht B", &sees("mdns-test-b"));
        wait(&fb, "B sieht A", &sees("mdns-test-a"));
        assert!(misses("mdns-test-a")(&fa.borrow()));

        let start = Instant::now();
        b.stop();
        assert!(start.elapsed() < Duration::from_secs(3));
        // Der Thread ist weg, die Liste leer.
        assert!(fb.has_changed().is_err() && fb.borrow().is_empty());
        wait(&fa, "B ist weg", &misses("mdns-test-b"));

        let c = Discovery::start(announce("mdns-test-c")).unwrap();
        let fc = c.found();
        wait(&fa, "A sieht C", &sees("mdns-test-c"));
        drop(c);
        wait(&fa, "C ist weg", &misses("mdns-test-c"));
        let start = Instant::now();
        while fc.has_changed().is_ok() {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "Thread läuft noch"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
