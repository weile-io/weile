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
    /// Anzeigenamen der Personen, die in beiden Dokumenten erwähnt sind.
    pub shared_people: Vec<String>,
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

// ---------------------------------------------------------------------- Personen

/// Ein Wert mit Bezeichnung, z. B. `{label: "Arbeit", value: "anna@firma.de"}`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LabeledValue {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PostalAddress {
    pub label: String,
    pub street: String,
    pub postal_code: String,
    pub city: String,
    pub region: String,
    pub country: String,
}

/// Bearbeitbare Angaben zu einer Person. Alle Felder sind optional (leer).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PersonData {
    /// Anrede bzw. akademischer Titel, z. B. „Dr.“.
    pub prefix: String,
    pub first_name: String,
    pub last_name: String,
    pub nickname: String,
    pub company: String,
    pub department: String,
    /// Position/Funktion.
    pub job_title: String,
    pub emails: Vec<LabeledValue>,
    pub phones: Vec<LabeledValue>,
    pub addresses: Vec<PostalAddress>,
    pub urls: Vec<LabeledValue>,
    /// `""`, `"JJJJ-MM-TT"` oder `"--MM-TT"` (Jahr unbekannt, wie in vCard 4).
    pub birthday: String,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub id: String,
    #[serde(flatten)]
    pub data: PersonData,
    pub display_name: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub deleted_at: Option<i64>,
}

/// Ein Stand aus der Historie einer Person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonVersion {
    /// Beginn der (ggf. zusammengefassten) Bearbeitung.
    pub valid_from: i64,
    pub last_edit: i64,
    pub data: PersonData,
    pub deleted_at: Option<i64>,
}

/// Eine in einem Dokument erwähnte Person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MentionedPerson {
    pub person: Person,
    /// Stand zur Ankerzeit des Dokuments, falls die Person damals schon erfasst war.
    pub then: Option<PersonData>,
}

/// Ergebnis eines Imports (z. B. aus vCard).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub created: Vec<Person>,
    /// Übersprungen, weil schon vorhanden: Anzeigename und Grund.
    pub skipped: Vec<ImportSkip>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportSkip {
    pub name: String,
    pub reason: String,
}

/// Eine Person im JSON-Export: aktueller Stand plus Historie.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportPerson {
    pub format: u32,
    #[serde(flatten)]
    pub person: Person,
    pub history: Vec<PersonVersion>,
}
