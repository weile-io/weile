//! Erzeugt `src/api/generated.ts` aus den Rust-Typen, die über `invoke` ans Frontend gehen, und
//! prüft, dass die Datei im Repository aktuell ist. So fällt jede Abweichung zwischen serde und
//! den TypeScript-Typen beim Testen auf statt zur Laufzeit.
//!
//! Nach einer Änderung an einem dieser Typen neu erzeugen:
//! `WEILE_UPDATE_BINDINGS=1 cargo test -p weile-app bindings`
//!
//! Abhängigkeiten (z. B. `PersonData` in `Person`) kommen von selbst mit; hier stehen nur die
//! Typen, die ein Befehl direkt annimmt oder zurückgibt.

use std::collections::BTreeMap;
use std::path::Path;
use ts_rs::{Config, TypeVisitor, TS};

const HEADER: &str = "\
// Erzeugt aus den Rust-Typen (src-tauri/src/bindings.rs). Nicht von Hand ändern, sondern neu
// erzeugen: WEILE_UPDATE_BINDINGS=1 cargo test -p weile-app bindings
";

/// Sammelt die Deklarationen eines Typs und aller Typen, die er verwendet, nach Namen sortiert.
struct Collect<'a> {
    cfg: &'a Config,
    decls: BTreeMap<String, String>,
}

impl TypeVisitor for Collect<'_> {
    fn visit<T: TS + 'static + ?Sized>(&mut self) {
        // Nur Typen mit eigener Deklaration (keine Zahlen, Strings, Vec …).
        if T::output_path().is_none() {
            return;
        }
        let name = T::ident(self.cfg);
        if self.decls.contains_key(&name) {
            return;
        }
        let decl = format!(
            "{}export {}\n",
            T::docs().unwrap_or_default(),
            T::decl(self.cfg)
        );
        self.decls.insert(name, decl);
        T::visit_dependencies(self);
    }
}

fn generate() -> String {
    use weile_core::*;
    let cfg = Config::new().with_large_int("number");
    let mut c = Collect {
        cfg: &cfg,
        decls: BTreeMap::new(),
    };
    c.visit::<Document>();
    c.visit::<TopicSummary>();
    c.visit::<DocumentHeads>();
    c.visit::<crate::LoadedDocument>();
    c.visit::<crate::TitleBase>();
    c.visit::<crate::SavedTitle>();
    c.visit::<SaveBase>();
    c.visit::<SaveResult>();
    c.visit::<HistoryPoint>();
    c.visit::<BlockVersion>();
    c.visit::<NearDocument>();
    c.visit::<ParallelDocument>();
    c.visit::<SearchHit>();
    c.visit::<ExportFile>();
    c.visit::<Task>();
    c.visit::<blocks::TaskEdit>();
    c.visit::<SavedLink>();
    c.visit::<crate::links::FetchedPage>();
    c.visit::<graph::Graph>();
    c.visit::<Person>();
    c.visit::<crate::LoadedPerson>();
    c.visit::<crate::PersonBase>();
    c.visit::<PersonVersion>();
    c.visit::<MentionedPerson>();
    c.visit::<ImportResult>();
    c.visit::<calendar::Calendar>();
    c.visit::<calendar::CalendarEvent>();
    c.visit::<attachments::Added>();
    c.visit::<crate::attachments::Presence>();
    c.visit::<agent_log::AgentLogEntry>();
    c.visit::<crate::mail::Info>();
    c.visit::<crate::autostart::Status>();
    c.visit::<crate::background::Status>();
    c.visit::<crate::background::QuitQuestion>();
    c.visit::<crate::reminders::Settings>();
    c.visit::<crate::SharedSettings>();
    c.visit::<crate::claude_desktop::Status>();
    c.visit::<crate::agent::Status>();
    c.visit::<crate::backups::Status>();
    c.visit::<crate::library::OpenResult>();
    c.visit::<crate::sync::SyncStatus>();
    c.visit::<crate::sync::Target>();
    c.visit::<crate::sync::ConnectMode>();
    c.visit::<crate::sync::SyncConnected>();
    c.visit::<crate::sync::PairingEnd>();
    c.visit::<crate::sync::SyncCheckReport>();
    c.visit::<crate::sync::SyncConflictView>();
    c.visit::<crate::sync::SyncQuestionView>();
    c.visit::<crate::sync::SyncNotice>();
    c.visit::<AdoptedOver>();
    c.visit::<ReplacedVersion>();
    let mut out = HEADER.to_string();
    for decl in c.decls.values() {
        out.push('\n');
        out.push_str(decl);
    }
    out
}

#[test]
fn bindings() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/api/generated.ts");
    let fresh = generate();
    if std::env::var_os("WEILE_UPDATE_BINDINGS").is_some() {
        std::fs::write(&path, &fresh).unwrap();
        return;
    }
    // Unter Windows checkt git die Datei unter Umständen mit CRLF aus.
    let current = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        current == fresh,
        "src/api/generated.ts passt nicht zu den Rust-Typen. Neu erzeugen mit\n\
         WEILE_UPDATE_BINDINGS=1 cargo test -p weile-app bindings\n\
         und die Änderungen an src/api/types.ts, memory.ts usw. nachziehen."
    );
}
