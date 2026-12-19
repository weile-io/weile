//! Daten für die Graphansicht: alle Dokumente (nicht im Papierkorb) und Personen samt ihren
//! Verbindungen (Links, Tags, Erwähnungen). Das Layout macht die Oberfläche.

use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::model::{DocumentMeta, Person};
use crate::{Result, Store};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "GraphData"))]
#[serde(rename_all = "camelCase")]
pub struct Graph {
    pub documents: Vec<DocumentMeta>,
    pub people: Vec<GraphPerson>,
    /// Links zwischen Dokumenten: (Quelle, Ziel), jedes Paar einmal.
    pub links: Vec<(String, String)>,
    /// (Dokument, Tag), jedes Paar einmal.
    pub tags: Vec<(String, String)>,
    /// (Dokument, Person), jedes Paar einmal.
    pub mentions: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct GraphPerson {
    pub id: String,
    pub display_name: String,
}

impl From<Person> for GraphPerson {
    fn from(p: Person) -> Self {
        Self {
            id: p.id,
            display_name: p.display_name,
        }
    }
}

impl Store {
    /// Alles für die Graphansicht. Verbindungen nur zwischen Dingen, die nicht im Papierkorb liegen;
    /// Links eines Dokuments auf sich selbst fallen weg.
    pub fn graph(&self) -> Result<Graph> {
        let documents = self.list_all_documents()?;
        let people: Vec<GraphPerson> = self
            .list_people(None, None)?
            .into_iter()
            .map(GraphPerson::from)
            .collect();
        let pairs = |sql: &str| -> Result<Vec<(String, String)>> {
            let mut stmt = self.conn.prepare(sql)?;
            let rows = stmt.query_map(params![], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        };
        let links = pairs(
            "SELECT DISTINCT l.source_document_id, l.target_document_id FROM links l \
             JOIN documents s ON s.id = l.source_document_id AND s.deleted_at IS NULL \
             JOIN documents t ON t.id = l.target_document_id AND t.deleted_at IS NULL \
             WHERE l.source_document_id <> l.target_document_id \
             ORDER BY 1, 2",
        )?;
        let tags = pairs(
            "SELECT DISTINCT g.document_id, g.tag FROM tags g \
             JOIN documents d ON d.id = g.document_id AND d.deleted_at IS NULL ORDER BY 1, 2",
        )?;
        let mentions = pairs(
            "SELECT DISTINCT m.document_id, m.person_id FROM mentions m \
             JOIN documents d ON d.id = m.document_id AND d.deleted_at IS NULL \
             JOIN people p ON p.id = m.person_id AND p.deleted_at IS NULL ORDER BY 1, 2",
        )?;
        Ok(Graph {
            documents,
            people,
            links,
            tags,
            mentions,
        })
    }
}
