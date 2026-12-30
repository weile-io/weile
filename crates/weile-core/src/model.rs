//! Datentypen: BlockNote-Blöcke (wie sie das Frontend schickt) und die API-Typen des Kerns.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use crate::blocks::TaskStatus;

/// Ein Block im BlockNote-Format (`editor.document`).
///
/// `props` und `content` werden nicht weiter typisiert: Der Kern speichert sie verlustfrei
/// und liest nur gezielt Text, Links (`docLink`) und Tags (`tag`) heraus.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "BlockJson"))]
pub struct Block {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default = "empty_object")]
    #[cfg_attr(feature = "ts", ts(type = "Record<string, unknown>"))]
    pub props: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional, type = "unknown"))]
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

/// Art eines Dokuments: Notiz (hängt an einer Ankerzeit, steht in der Timeline), Thema
/// (allgemein gültig, z. B. zu einem Projekt; ohne Zeitpunkt, nicht in der Timeline) oder Canvas
/// (Karten und Pfeile auf einer Fläche; mit Ankerzeit in der Timeline wie eine Notiz).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DocumentKind {
    #[default]
    Note,
    Topic,
    Canvas,
}

impl DocumentKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::Topic => "topic",
            Self::Canvas => "canvas",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "note" => Some(Self::Note),
            "topic" => Some(Self::Topic),
            "canvas" => Some(Self::Canvas),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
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
    /// Notiz oder Thema; fehlt in älteren Exporten (dann Notiz).
    #[serde(default)]
    pub kind: DocumentKind,
    /// Von einem KI-Agenten angelegt (über MCP).
    #[serde(default)]
    pub agent_created: bool,
    /// Letzte Änderung durch einen KI-Agenten (ms UTC), falls es eine gab.
    #[serde(default)]
    pub agent_changed_at: Option<i64>,
}

/// Ein Thema in der Themenliste: das Dokument und die Notizen, die darauf verweisen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TopicSummary {
    #[serde(flatten)]
    pub meta: DocumentMeta,
    /// Anzahl der Notizen (nicht im Papierkorb), die das Thema per `@` verlinken.
    pub mentions: i64,
    /// Späteste Ankerzeit dieser Notizen.
    pub last_mention_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "DocumentData"))]
#[serde(rename_all = "camelCase")]
pub struct Document {
    #[serde(flatten)]
    pub meta: DocumentMeta,
    pub blocks: Vec<Block>,
}

/// Was die Oberfläche von einem Objekt gesehen hat, als undurchsichtige Marke (JSON wie `bases`, siehe
/// `sync::basis`). Der Aufrufer reicht sie unverändert zurück.
pub type Heads = String;

/// Marken eines Dokuments, wie es angezeigt ist.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DocumentHeads {
    pub meta: Heads,
    pub structure: Heads,
    /// Je Block-ID.
    pub blocks: BTreeMap<String, Heads>,
}

/// Ein seit dem Ausgangsstand bearbeiteter oder entfernter Block.
///
/// `heads` und `before` sind ein Paar: Sie beschreiben denselben Stand und werden nur zusammen ersetzt, aus dem Laden,
/// aus `SaveResult::merged` oder nach `SaveResult::saved`. Eine alte Marke mit neuem `before` beschriebe einen Stand, den
/// es nie gab; dann kann eine Eingabe still verloren gehen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct EditedBlock {
    pub id: String,
    /// `None`: Den Block gab es im Ausgangsstand nicht.
    pub heads: Option<Heads>,
    /// Was der Editor davor zeigte (`children` zählt nicht); `None`: hier neu angelegt oder wieder eingefügt.
    pub before: Option<Block>,
}

/// Der Stand, von dem eine Speicherung ausging. Jede Marke gehört zu dem Inhalt, der mit ihr geladen oder gespeichert
/// wurde (siehe `EditedBlock`); das gilt auch für `structure` und die Reihenfolge, von der der Editor ausging.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SaveBase {
    pub meta: Heads,
    pub edited: Vec<EditedBlock>,
    pub removed: Vec<EditedBlock>,
    /// `None`: Reihenfolge und Einrückung hier nicht geändert.
    pub structure: Option<Heads>,
}

/// Der Stand nach einer Speicherung, wenn er vom Gesendeten abweicht.
///
/// `title` und `heads.meta` sind ein Paar wie Block und Marke: beide übernehmen oder, solange hier am Titel geschrieben
/// wird, den alten Titel mit seiner alten Marke behalten.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct MergedDocument {
    pub title: String,
    pub blocks: Vec<Block>,
    pub heads: DocumentHeads,
}

/// Die Felder ab `saved` füllt nur eine Speicherung mit Ausgangsstand.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SaveResult {
    pub created: Vec<String>,
    pub updated: Vec<String>,
    pub deleted: Vec<String>,
    pub structure_changed: bool,
    /// Die Marken für die nächste Bearbeitung, falls der Editor bei seinem Inhalt bleibt. Jede bildet mit dem Gesendeten
    /// das neue Paar `heads`/`before`: `before` ist, was gesendet wurde (bei einem gelöschten Block nichts), nicht, was
    /// inzwischen im Editor steht. Genannt ist jeder geschriebene (auch gelöschte) Block und jeder bearbeitete, für den
    /// nichts zu schreiben war, wenn die Marke in `SaveBase` schon die jetzige war.
    ///
    /// Stand die Eingabe durch eine Fassung da, die der Editor nicht kennt, fehlt der Block hier: Mit deren Marke gölte
    /// ein hier ebenfalls gesetzter Haken nicht mehr als Eingabe und ginge mit, wenn das andere Gerät seinen zurücknimmt.
    /// Der Editor behält dann Marke **und** `before` und schickt seine Änderung wieder mit. Fehlt ein gelöschter Block,
    /// gab es ihn schon nicht mehr: Er behält die Marke, `before` wird `None`; wieder eingefügt ist er eine neue Eingabe.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<BTreeMap<String, Heads>>"))]
    pub saved: BTreeMap<String, Heads>,
    /// Dasselbe für die Reihenfolge, falls sie geschrieben wurde. Fehlt sie, behält der Editor die alte Marke **und** die
    /// alte Reihenfolge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub saved_structure: Option<Heads>,
    /// Der neue Stand mit seinen Marken, falls er vom Gesendeten abweicht. Blöcke und Marken nur zusammen übernehmen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub merged: Option<MergedDocument>,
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
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HistoryPoint {
    pub at: i64,
}

/// Eine Fassung eines einzelnen Blocks (Historie pro Block). Bearbeitungen innerhalb des
/// Zusammenfassungsfensters bilden eine Fassung von `at` bis `until`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BlockVersion {
    pub version_id: i64,
    pub at: i64,
    pub until: i64,
    /// Block wurde hier entfernt; dann ist `block` leer.
    pub deleted: bool,
    /// Der Block ohne Kinder (die haben ihre eigene Historie).
    pub block: Option<Block>,
    /// Diese Fassung hat ein KI-Agent geschrieben.
    #[serde(default)]
    pub by_agent: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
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
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ParallelDocument {
    #[serde(flatten)]
    pub meta: DocumentMeta,
    /// Zeitraum, in dem das andere Dokument parallel bearbeitet wurde.
    pub from: i64,
    pub to: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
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
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ExportFile {
    pub id: String,
    /// Dateiname ohne Endung, z. B. `2026-12-06_1432_Planung`.
    pub name: String,
    pub markdown: String,
}

/// Neue Fälligkeit einer Aufgabe (für `Store::set_task_due`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DueInput {
    pub at: i64,
    pub all_day: bool,
    /// IANA-Zone, in der die Fälligkeit gemeint ist.
    pub tz: String,
}

/// Eine Aufgabe: ein Checklisten-Block (`checkListItem`) in einem Dokument.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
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
    /// Phase auf dem Board, abgeleitet aus Haken und Status-Chip (siehe `blocks::task_status`).
    pub status: TaskStatus,
    /// Das Dokument, in dem die Aufgabe steht.
    pub document: DocumentMeta,
}

/// Ein gespeicherter Link: ein `bookmark`-Block in einem Dokument.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SavedLink {
    pub document_id: String,
    pub block_id: String,
    pub url: String,
    /// Leer, solange keiner abgerufen oder eingetragen ist.
    pub title: String,
    pub description: String,
    /// Eigene Tags des Links (nicht die übrigen des Dokuments).
    pub tags: Vec<String>,
    /// Seit wann der Block ein Link ist (ms UTC).
    pub saved_at: i64,
    /// Das Dokument, in dem der Link steht.
    pub document: DocumentMeta,
}

// ---------------------------------------------------------------------- Personen

/// Ein Wert mit Bezeichnung, z. B. `{label: "Arbeit", value: "anna@firma.de"}`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct LabeledValue {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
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
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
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
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub id: String,
    #[serde(flatten)]
    pub data: PersonData,
    pub display_name: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub deleted_at: Option<i64>,
    /// Von einem KI-Agenten angelegt (über MCP).
    #[serde(default)]
    pub agent_created: bool,
}

/// Ein Stand aus der Historie einer Person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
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
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct MentionedPerson {
    pub person: Person,
    /// Stand zur Ankerzeit des Dokuments, falls die Person damals schon erfasst war.
    pub then: Option<PersonData>,
}

/// Ergebnis eines Imports (z. B. aus vCard).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub created: Vec<Person>,
    /// Übersprungen, weil schon vorhanden: Anzeigename und Grund.
    pub skipped: Vec<ImportSkip>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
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
