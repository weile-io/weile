//! Hybride logische Uhr (HLC). Ein Zeitstempel ist ein `i64`:
//! `(wall_ms << 16) | counter`. Die Systemuhr allein reicht nicht, weil sie zurückspringen kann;
//! deshalb merkt sich die Uhr den letzten Wert und liefert immer einen größeren.

/// Hybride logische Uhr. `last` ist der zuletzt vergebene oder beobachtete Zeitstempel.
#[derive(Debug, Clone)]
pub struct Clock {
    last: i64,
}

impl Clock {
    /// Startet die Uhr mit dem größten bekannten Zeitstempel (z. B. aus der Datenbank).
    pub fn new(last: i64) -> Clock {
        Clock { last }
    }

    /// Vergibt den nächsten Zeitstempel. Er ist immer größer als alle bisherigen, auch wenn
    /// `now_ms` hinter dem letzten Wert zurückliegt.
    pub fn tick(&mut self, now_ms: i64) -> i64 {
        self.last = (now_ms << 16).max(self.last + 1);
        self.last
    }

    /// Übernimmt einen fremden Zeitstempel, damit die nächste Vergabe darüber liegt.
    pub fn observe(&mut self, remote: i64) {
        self.last = self.last.max(remote);
    }

    /// Letzter vergebener oder beobachteter Zeitstempel.
    pub fn last(&self) -> i64 {
        self.last
    }
}

/// Wanduhr-Anteil (Unix-Millisekunden) eines Zeitstempels.
pub fn wall_ms(hlc: i64) -> i64 {
    hlc >> 16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tick_uses_wall_time() {
        assert_eq!(Clock::new(0).tick(1_000), 1_000 << 16);
    }

    #[test]
    fn tick_is_strictly_increasing_within_same_ms() {
        let mut clock = Clock::new(0);
        let first = clock.tick(1_000);
        let second = clock.tick(1_000);
        assert_eq!(second, first + 1);
    }

    #[test]
    fn tick_survives_clock_going_backwards() {
        let mut clock = Clock::new(0);
        let first = clock.tick(5_000);
        let second = clock.tick(1_000);
        assert!(second > first);
    }

    #[test]
    fn observe_moves_clock_forward() {
        let mut clock = Clock::new(0);
        clock.observe(9_000 << 16);
        assert!(clock.tick(1_000) > 9_000 << 16);
    }

    #[test]
    fn wall_ms_roundtrip() {
        let mut clock = Clock::new(0);
        assert_eq!(wall_ms(clock.tick(1_234)), 1_234);
    }
}
