//! Meldungen auf Englisch (F24). Eigene Testdatei, also eigener Prozess: Die Sprache gilt
//! prozessweit, und die übrigen Tests prüfen die deutschen Texte. Nur ein Test, damit
//! kein zweiter parallel umschaltet.

use weile_core::i18n::{lang, set_lang, Lang};
use weile_core::*;

#[test]
fn messages_follow_the_language() {
    let store = Store::open_in_memory().unwrap();

    set_lang(Lang::En);
    assert_eq!(lang(), Lang::En);
    let err = store.get_document("fehlt").unwrap_err().to_string();
    assert_eq!(err, "Not found: Document fehlt");

    set_lang(Lang::De);
    let err = store.get_document("fehlt").unwrap_err().to_string();
    assert_eq!(err, "Nicht gefunden: Dokument fehlt");

    let n = 3;
    set_lang(Lang::En);
    let en = (tr!("{n} Aufgaben", "{n} tasks"), tr!("Hallo", "Hello"));
    set_lang(Lang::De);
    let de = (tr!("{} Aufgaben", "{} tasks", n), tr!("Hallo", "Hello"));
    assert_eq!(en, ("3 tasks".to_string(), "Hello".to_string()));
    assert_eq!(de, ("3 Aufgaben".to_string(), "Hallo".to_string()));

    // Unbekannter Cloud-Speicher: der Ersatzname folgt der Sprache.
    let box_dir = std::path::Path::new("/Users/a/Library/CloudStorage/Box-Box/x");
    set_lang(Lang::En);
    let en = library::sync_service(box_dir);
    set_lang(Lang::De);
    assert_eq!(en.as_deref(), Some("a cloud storage service"));
    assert_eq!(
        library::sync_service(box_dir).as_deref(),
        Some("einem Cloud-Speicher")
    );
}
