//! Zugang für KI-Agenten über das Model Context Protocol (MCP).
//!
//! Die App startet den Server auf Wunsch (Einstellung, standardmäßig aus) im selben Prozess und
//! teilt sich den `Store` mit der Oberfläche. Transport ist Streamable HTTP auf 127.0.0.1 mit
//! Bearer-Token; siehe `http` für die Schutzschichten.
//!
//! Lesen: Suche, Zeitraum, Dokument (auch frühere Stände), zeitlicher Kontext, Historie, Themen,
//! Aufgaben, Tags, Personen (Kontaktdaten nur mit eigener Freigabe).
//! Jeder Aufruf landet im Zugriffsprotokoll (`weile_core::agent_log`), das die App anzeigt.
//! Schreiben: nur neue Dokumente und Personen anlegen, und nur wenn erlaubt. Bestehende Dokumente bleiben
//! unberührt, weil der Editor sonst mit seinem Stand die Änderung des Agenten überschreiben würde.

pub mod http;
pub mod markdown;
pub mod people;
pub mod server;
pub mod tasks;
pub mod time;
pub mod tools;

pub use http::{new_token, start, Running};
pub use server::{OnAccess, OnChange, Shared, WeileServer};
