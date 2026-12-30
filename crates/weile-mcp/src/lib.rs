//! Zugang für KI-Agenten über das Model Context Protocol (MCP).
//!
//! Die App startet den Server auf Wunsch (Einstellung, standardmäßig aus) im selben Prozess und
//! teilt sich den `Store` mit der Oberfläche. Transport ist Streamable HTTP auf 127.0.0.1 mit
//! Bearer-Token; siehe `http` für die Schutzschichten. Claude Desktop startet lokale Server als
//! Programm; dafür gibt es eine Brücke von stdio zu diesem Server (`bridge`).
//!
//! Lesen: Suche, Zeitraum, Dokument (auch frühere Stände), zeitlicher Kontext, Historie, Themen,
//! Aufgaben, Tags, Personen (Kontaktdaten nur mit eigener Freigabe).
//! Jeder Aufruf landet im Zugriffsprotokoll (`weile_core::agent_log`), das die App anzeigt.
//! Schreiben, jeweils nur mit eigener Freigabe: Notizen und Themen anlegen, Personen anlegen,
//! bestehende Dokumente ändern (Blöcke, Titel, Zeit, Art, Aufgaben, Text anhängen; siehe `edit`),
//! in den Papierkorb legen, Personen ändern, Anhänge lesen und Dateien anhängen (siehe `files`). Was ein Agent schreibt, ist
//! markiert und steht als eigene Fassung in der Historie (`Store::as_agent`).

pub mod bridge;
pub mod edit;
pub mod endpoint;
pub mod files;
pub mod http;
pub mod markdown;
pub mod people;
pub(crate) mod redact;
pub mod server;
pub mod tasks;
pub mod time;
pub mod tools;

pub use http::{new_token, start, Running};
pub use server::{IsOpen, OnAccess, OnChange, Shared, WeileServer};
