//! Nachrichten der Kopplung. Platzhalter: Aufgabe 9 füllt die Varianten aus.

use serde::{Deserialize, Serialize};

/// Kopplungsnachrichten, getaggt wie `Msg`. Aufgabe 9 ersetzt die Platzhalter-Variante.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "p", rename_all = "snake_case")]
pub(crate) enum PairMsg {
    /// Platzhalter, damit die Aufzählung serialisierbar ist.
    Placeholder,
}
