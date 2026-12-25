//! Umgebungen DEV, TEST, PROD: eigene Ordner (Bibliothek, Einstellungen), eigene Einzelinstanz,
//! eigene Ports (Agent, Sync). So kann eine Entwicklungs- oder Testversion neben der echten laufen,
//! ohne deren Daten anzufassen.
//!
//! Unterschieden wird über den Identifier, denn an ihm hängen in Tauri die App-Ordner
//! (`app_data_dir`, `app_config_dir`) und die Sperre des Einzelinstanz-Plugins:
//! - **PROD** `io.weile.desktop`: nur ausdrücklich mit `--config src-tauri/tauri.prod.conf.json`
//!   (Bundle-Workflow mit Umgebung „prod“, für Releases).
//! - **TEST** `io.weile.desktop.test`: `tauri.conf.json`, also jeder Release-Build ohne Angabe,
//!   auch ein lokaler `tauri build`.
//! - **DEV** `io.weile.desktop.dev`: jeder Debug-Build (`tauri dev`), automatisch per [`configure`].

use tauri::{Config, Runtime};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Env {
    Dev,
    Test,
    Prod,
    /// Nur in Tests: eine Umgebung ohne Abgleich ([`Env::sync_available`]).
    #[cfg(test)]
    NoSync,
}

const DEV_SUFFIX: &str = ".dev";
const TEST_SUFFIX: &str = ".test";
#[cfg(test)]
pub const NO_SYNC_SUFFIX: &str = ".nosync";

impl Env {
    pub fn of(config: &Config) -> Self {
        #[cfg(test)]
        if config.identifier.ends_with(NO_SYNC_SUFFIX) {
            return Env::NoSync;
        }
        if config.identifier.ends_with(DEV_SUFFIX) {
            Env::Dev
        } else if config.identifier.ends_with(TEST_SUFFIX) {
            Env::Test
        } else {
            Env::Prod
        }
    }

    /// Kennzeichen für Fenstertitel und Tray; PROD hat keines.
    pub fn label(self) -> Option<&'static str> {
        match self {
            Env::Dev => Some("DEV"),
            Env::Test => Some("TEST"),
            Env::Prod => None,
            #[cfg(test)]
            Env::NoSync => None,
        }
    }

    /// Standardport des Agenten-Servers, je Umgebung verschieden, damit sie gleichzeitig laufen.
    pub fn default_agent_port(self) -> u16 {
        match self {
            Env::Prod => 47_321,
            Env::Test => 47_322,
            Env::Dev => 47_323,
            #[cfg(test)]
            Env::NoSync => 47_324,
        }
    }

    /// Standardport des Abgleichs zwischen Geräten (`sync`), ebenso je Umgebung verschieden.
    pub fn default_sync_port(self) -> u16 {
        match self {
            Env::Prod => 47_331,
            Env::Test => 47_332,
            Env::Dev => 47_333,
            #[cfg(test)]
            Env::NoSync => 47_334,
        }
    }

    /// Gibt es den Abgleich in dieser Umgebung? Inzwischen in jeder; eingeschaltet wird er immer von Hand.
    /// Der Schalter bleibt: Zeigt der Test mit echten Geräten (`docs/SYNC_TESTING.md`) etwas Ernstes, lässt sich der
    /// Abgleich in PROD hier wieder herausnehmen.
    pub fn sync_available(self) -> bool {
        match self {
            Env::Dev | Env::Test | Env::Prod => true,
            #[cfg(test)]
            Env::NoSync => false,
        }
    }
}

/// Debug-Builds laufen immer als DEV, auch ohne eigene Konfigurationsdatei: Ein vergessenes
/// Flag darf nie die echte Bibliothek treffen.
pub fn configure<R: Runtime>(ctx: &mut tauri::Context<R>) {
    if cfg!(debug_assertions) {
        dev_config(ctx.config_mut());
    }
}

fn dev_config(config: &mut Config) {
    if Env::of(config) == Env::Dev {
        return;
    }
    let base = config
        .identifier
        .strip_suffix(TEST_SUFFIX)
        .unwrap_or(&config.identifier)
        .to_string();
    config.identifier = format!("{base}{DEV_SUFFIX}");
    if let Some(name) = config.product_name.as_mut() {
        let base = name.strip_suffix(" Test").unwrap_or(name);
        *name = format!("{base} Dev");
    }
}

/// Fenstertitel bzw. Tooltip: „Weile“, „Weile (DEV)“, „Weile (TEST)“.
pub fn title(env: Env) -> String {
    match env.label() {
        Some(l) => format!("Weile ({l})"),
        None => "Weile".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(id: &str, name: &str) -> Config {
        let mut c: Config = serde_json::from_value(serde_json::json!({
            "identifier": id,
            "productName": name,
        }))
        .unwrap();
        c.identifier = id.into();
        c
    }

    #[test]
    fn environment_follows_identifier() {
        assert_eq!(Env::of(&config("io.weile.desktop", "Weile")), Env::Prod);
        assert_eq!(
            Env::of(&config("io.weile.desktop.test", "Weile Test")),
            Env::Test
        );
        assert_eq!(
            Env::of(&config("io.weile.desktop.dev", "Weile Dev")),
            Env::Dev
        );
    }

    #[test]
    fn debug_builds_become_dev() {
        for (id, name) in [
            ("io.weile.desktop", "Weile"),
            ("io.weile.desktop.test", "Weile Test"),
            ("io.weile.desktop.dev", "Weile Dev"),
        ] {
            let mut c = config(id, name);
            dev_config(&mut c);
            assert_eq!(c.identifier, "io.weile.desktop.dev", "{id}");
            assert_eq!(c.product_name.as_deref(), Some("Weile Dev"), "{id}");
        }
    }

    #[test]
    fn each_environment_has_its_own_port_and_title() {
        let ports = [Env::Prod, Env::Test, Env::Dev].map(Env::default_agent_port);
        assert_eq!(ports, [47_321, 47_322, 47_323]);
        assert_eq!(title(Env::Prod), "Weile");
        assert_eq!(title(Env::Test), "Weile (TEST)");
    }

    #[test]
    fn ports_differ_per_environment() {
        let all = [Env::Prod, Env::Test, Env::Dev];
        let ports = all.map(Env::default_sync_port);
        assert_eq!(ports, [47_331, 47_332, 47_333]);
        let agent = all.map(Env::default_agent_port);
        assert!(ports.iter().all(|p| !agent.contains(p)));
        assert_eq!(all.map(Env::sync_available), [true, true, true]);
    }
}
