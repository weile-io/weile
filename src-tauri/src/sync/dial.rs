//! Wann eine Meldung aus dem Netz einen Verbindungsversuch wert ist.
//!
//! Ankündigungen sind ungeprüft, jeder im Netz kann sie fälschen und beliebig oft ändern.
//! `Running::connect` bricht die Wartezeit nach Fehlschlägen ab; ohne Grenze hielte ein Störer den
//! Verbindungsaufbau dauernd beschäftigt. Deshalb zählt nur, wenn sich die Adressen eines
//! gekoppelten Geräts wirklich geändert haben, und höchstens alle [`EVERY`] je Gerät. Läuft eine
//! Sitzung, wird nichts übergeben; endet sie, kommen die Adressen dran, die dann gemeldet sind.

use std::collections::{BTreeSet, HashMap};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use weile_sync::Found;

pub const EVERY: Duration = Duration::from_secs(5);

/// Was `Running::connect` zuletzt je Gerät bekam.
#[derive(Default)]
pub struct Dialer(HashMap<String, Given>);

struct Given {
    /// Leer: Das Gerät war seither aus der Liste verschwunden. Taucht es wieder auf (aufgewacht,
    /// zurück im WLAN), lohnt sich ein Versuch auch unter denselben Adressen.
    addrs: BTreeSet<SocketAddr>,
    at: Instant,
}

/// Ein fälliger Aufruf von `Running::connect`.
pub type Call = (String, Vec<SocketAddr>);

impl Dialer {
    /// Vergisst die Adressen von Geräten, die nicht mehr gemeldet werden. Bei jeder neuen Liste zu
    /// rufen.
    pub fn list_changed(&mut self, found: &[Found]) {
        for (id, given) in &mut self.0 {
            if !found.iter().any(|f| f.device_id == *id) {
                given.addrs.clear();
            }
        }
    }

    /// Meldet sich ein Gerät mit anderen Adressen als den zuletzt übergebenen? Sonst gibt es nichts
    /// zu tun, und niemand muss in der Bibliothek nach den Gegenstellen sehen.
    pub fn has_news(&self, found: &[Found]) -> bool {
        found.iter().any(|f| self.is_new(f))
    }

    fn is_new(&self, f: &Found) -> bool {
        let given = self.0.get(&f.device_id);
        given.is_none_or(|g| g.addrs != f.addrs.iter().copied().collect())
    }

    /// Fällige Aufrufe und der Zeitpunkt, zu dem ein zurückgestellter fällig wird. `peers`:
    /// gekoppelte Geräte und ob gerade eine Sitzung läuft.
    pub fn due(
        &mut self,
        found: &[Found],
        peers: &HashMap<String, bool>,
        now: Instant,
    ) -> (Vec<Call>, Option<Instant>) {
        let (mut calls, mut later) = (Vec::new(), None);
        for f in found {
            if !self.is_new(f) || peers.get(&f.device_id) != Some(&false) {
                continue;
            }
            let next = self.0.get(&f.device_id).map(|g| g.at + EVERY);
            if let Some(at) = next.filter(|at| *at > now) {
                later = Some(later.map_or(at, |l: Instant| l.min(at)));
                continue;
            }
            let given = Given {
                addrs: f.addrs.iter().copied().collect(),
                at: now,
            };
            self.0.insert(f.device_id.clone(), given);
            calls.push((f.device_id.clone(), f.addrs.clone()));
        }
        (calls, later)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(id: &str, hosts: &[u8]) -> Found {
        Found {
            device_id: id.into(),
            name: id.into(),
            library_hash: String::new(),
            addrs: hosts.iter().map(|h| ([10, 0, 0, *h], 1).into()).collect(),
        }
    }

    fn peers(list: &[(&str, bool)]) -> HashMap<String, bool> {
        list.iter().map(|(id, c)| (id.to_string(), *c)).collect()
    }

    /// Fällige Geräte und Zurückstellung für eine neue Liste.
    fn step(
        d: &mut Dialer,
        list: &[Found],
        p: &HashMap<String, bool>,
        now: Instant,
    ) -> (usize, Option<Instant>) {
        d.list_changed(list);
        let (calls, later) = d.due(list, p, now);
        (calls.len(), later)
    }

    #[test]
    fn only_paired_devices_with_new_addresses() {
        let (mut d, now) = (Dialer::default(), Instant::now());
        let p = peers(&[("a", false)]);
        let list = [found("a", &[1, 2]), found("fremd", &[3])];
        assert!(d.has_news(&list));
        let (calls, later) = d.due(&list, &p, now);
        assert_eq!(calls, [("a".to_string(), list[0].addrs.clone())]);
        assert_eq!(later, None);
        // Dieselben Adressen, auch anders sortiert: nichts, egal wie viel später.
        let same = [found("a", &[2, 1])];
        assert!(!d.has_news(&same));
        let hour = now + Duration::from_secs(3600);
        assert_eq!(step(&mut d, &same, &p, hour), (0, None));
    }

    #[test]
    fn a_flood_of_changes_gives_one_call_per_interval() {
        let (mut d, start) = (Dialer::default(), Instant::now());
        let p = peers(&[("a", false), ("b", false)]);
        let (mut calls, mut last) = (0, None);
        // 20 s lang alle 200 ms andere Adressen, dazwischen verschwindet das Gerät auch.
        for i in 0..100u32 {
            let now = start + Duration::from_millis(200) * i;
            let list = if i % 3 == 0 {
                vec![]
            } else {
                vec![found("a", &[i as u8])]
            };
            let (n, later) = step(&mut d, &list, &p, now);
            if n > 0 {
                assert!(last.is_none_or(|l| now >= l + EVERY));
                last = Some(now);
            } else if !list.is_empty() {
                assert_eq!(later, last.map(|l| l + EVERY));
            }
            calls += n;
        }
        assert!((3..=4).contains(&calls), "{calls}");
        // Ein anderes Gerät ist davon nicht betroffen.
        assert_eq!(d.due(&[found("b", &[1])], &p, last.unwrap()).0.len(), 1);
    }

    #[test]
    fn a_session_only_remembers() {
        let (mut d, now) = (Dialer::default(), Instant::now());
        let list = [found("a", &[1])];
        assert_eq!(step(&mut d, &list, &peers(&[("a", true)]), now), (0, None));
        // Sie endet: Jetzt kommen die gemeldeten Adressen dran.
        assert!(d.has_news(&list));
        assert_eq!(step(&mut d, &list, &peers(&[("a", false)]), now), (1, None));
    }

    #[test]
    fn a_device_that_comes_back_is_tried_again() {
        let (mut d, now) = (Dialer::default(), Instant::now());
        let (p, list) = (peers(&[("a", false)]), [found("a", &[1])]);
        assert_eq!(step(&mut d, &list, &p, now), (1, None));
        d.list_changed(&[]);
        // Sofort wieder da: erst nach der Pause.
        assert_eq!(step(&mut d, &list, &p, now), (0, Some(now + EVERY)));
        assert_eq!(step(&mut d, &list, &p, now + EVERY), (1, None));
    }
}
