//! Datentypen: BlockNote-Blöcke (wie sie das Frontend schickt) und die API-Typen des Kerns.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Ein Block im BlockNote-Format (`editor.document`).
///
/// `props` und `content` werden nicht weiter typisiert: Der Kern speichert sie verlustfrei
/// und liest nur gezielt Text, Links (`docLink`) und Tags (`tag`) heraus.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default = "empty_object")]
    pub props: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<Value>,
    #[serde(default)]
    pub children: Vec<Block>,
}

fn empty_object() -> Value {
    Value::Object(Default::default())
}

/// Reihenfolge und Verschachtelung eines Dokuments, nur aus IDs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructureNode {
    pub id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<StructureNode>,
}

/// Inhalt eines Blocks ohne Kinder (so wird er gespeichert und versioniert).
#[derive(Debug, Clone, PartialEq)]
pub struct FlatBlock {
    pub id: String,
    pub kind: String,
    /// Kanonisches JSON.
    pub props: String,
    /// Kanonisches JSON oder `None`.
    pub content: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentMeta {
    pub id: String,
    pub title: String,
    pub anchor_at: i64,
    pub anchor_tz: String,
    pub snippet: String,
    pub tags: Vec<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub deleted_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    #[serde(flatten)]
    pub meta: DocumentMeta,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveResult {
    pub created: Vec<String>,
    pub updated: Vec<String>,
    pub deleted: Vec<String>,
    pub structure_changed: bool,
}

impl SaveResult {
    pub fn is_empty(&self) -> bool {
        self.created.is_empty()
            && self.updated.is_empty()
            && self.deleted.is_empty()
            && !self.structure_changed
    }
}

/// Ein Zeitpunkt, zu dem sich ein Dokument geändert hat (für den Historien-Regler).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPoint {
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NearDocument {
    #[serde(flatten)]
    pub meta: DocumentMeta,
    /// Abstand der Ankerzeit zum Bezugsdokument in ms (negativ = früher).
    pub delta_ms: i64,
    pub shared_tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParallelDocument {
    #[serde(flatten)]
    pub meta: DocumentMeta,
    /// Zeitraum, in dem das andere Dokument parallel bearbeitet wurde.
    pub from: i64,
    pub to: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    #[serde(flatten)]
    pub meta: DocumentMeta,
    /// Textausschnitt mit Treffer; Treffer sind mit `[` `]` markiert.
    pub excerpt: String,
}
