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
    /// Anzahl offener Aufgaben im Dokument.
    #[serde(default)]
    pub open_tasks: i64,
    /// Früheste Fälligkeit einer offenen Aufgabe (ms UTC; ganztägig: Tagesbeginn).
    #[serde(default)]
    pub next_due_at: Option<i64>,
    #[serde(default)]
    pub next_due_all_day: bool,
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

/// Eine Fassung eines einzelnen Blocks (Historie pro Block). Bearbeitungen innerhalb des
/// Zusammenfassungsfensters bilden eine Fassung von `at` bis `until`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockVersion {
    pub version_id: i64,
    pub at: i64,
    pub until: i64,
    /// Block wurde hier entfernt; dann ist `block` leer.
    pub deleted: bool,
    /// Der Block ohne Kinder (die haben ihre eigene Historie).
    pub block: Option<Block>,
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

/// Ein Dokument im JSON-Export: aktueller Stand plus vollständige Historie (verlustfrei).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportDocument {
    /// Version des Exportformats.
    pub format: u32,
    #[serde(flatten)]
    pub document: Document,
    pub history: ExportHistory,
}

/// Rohdaten der Historientabellen; JSON-Spalten sind bereits geparst.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportHistory {
    pub block_versions: Vec<serde_json::Value>,
    pub structure_versions: Vec<serde_json::Value>,
    pub document_versions: Vec<serde_json::Value>,
}

/// Vom Frontend erzeugte Markdown-Datei (die Umwandlung braucht BlockNote).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportFile {
    pub id: String,
    /// Dateiname ohne Endung, z. B. `2026-12-06_1432_Planung`.
    pub name: String,
    pub markdown: String,
}

/// Neue Fälligkeit einer Aufgabe (für `Store::set_task_due`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DueInput {
    pub at: i64,
    pub all_day: bool,
    /// IANA-Zone, in der die Fälligkeit gemeint ist.
    pub tz: String,
}

/// Eine Aufgabe: ein Checklisten-Block (`checkListItem`) in einem Dokument.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub document_id: String,
    pub block_id: String,
    pub text: String,
    pub checked: bool,
    /// Seit wann abgehakt (ms UTC); `None` bei offenen Aufgaben.
    pub checked_at: Option<i64>,
    /// Fälligkeit (ms UTC); bei ganztägig der Beginn des lokalen Tags.
    pub due_at: Option<i64>,
    pub due_all_day: bool,
    /// Das Dokument, in dem die Aufgabe steht.
    pub document: DocumentMeta,
}
