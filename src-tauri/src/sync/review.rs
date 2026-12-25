//! Konflikte, Löschfragen und Übernommenes für die Oberfläche: wie im Kern (`weile_core::sync::review`), aber mit
//! Namen statt Kennungen der Geräte.

use std::collections::BTreeSet;

use serde::Serialize;
use weile_core::{
    tr, AdoptedOver, Block, ConflictSide, ConflictView, Error, PurgeQuestion, QuestionView, Result,
    Store, SyncConflict, SyncObject, SyncPeer,
};

/// Eine Fassung, die zur Wahl steht, siehe `weile_core::ConflictSide`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ConflictSide"))]
#[serde(rename_all = "camelCase")]
pub struct ConflictSideView {
    /// Für `syncResolveConflict`.
    pub uid: String,
    /// `null`: dieses Gerät.
    pub device: Option<String>,
    /// Letzte Bearbeitung der Fassung.
    pub at: i64,
    /// Das steht gerade da.
    pub current: bool,
    /// Der ganze Block ohne Unterblöcke; `null`: gelöscht (nur bei `conflict.kind` „deleted“) oder kein Block.
    pub block: Option<Block>,
    /// Titel bzw. Wert des Personenfelds (Listen: ein Eintrag je Zeile, Geburtstag wie gespeichert).
    pub text: Option<String>,
}

/// Ein offener Konflikt.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ConflictView"))]
#[serde(rename_all = "camelCase")]
pub struct SyncConflictView {
    pub conflict: SyncConflict,
    /// Titel der Notiz bzw. Name der Person; kann leer sein.
    pub title: String,
    /// Jedes mögliche Ergebnis einmal, das gezeigte zuerst.
    pub sides: Vec<ConflictSideView>,
    /// Nur neben einer Löschung: weitere Fassungen des Blocks. Löschen träfe auch sie; nach „Behalten“ stehen sie zur
    /// Wahl.
    pub more: Vec<ConflictSideView>,
    /// Worin sie sich unterscheiden: `type`, `content`, `props.<Schlüssel>`, `title` oder der Name des Personenfelds.
    /// Leer, wenn eine davon gelöscht ist.
    pub fields: Vec<String>,
    /// Fingerabdruck des Gezeigten; ist es bei der Wahl nicht mehr dasselbe, scheitert sie mit `settled`.
    pub seen: String,
}

/// Eine offene Löschfrage.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "PurgeQuestionView"))]
#[serde(rename_all = "camelCase")]
pub struct SyncQuestionView {
    pub question: PurgeQuestion,
    /// Name zu `question.deletedBy`; `null`: dieses Gerät.
    pub deleted_by: Option<String>,
    /// Namen zu `question.editedBy`, jeder einmal, dieses Gerät (`null`) zuerst. Kann auch das löschende nennen.
    pub edited_by: Vec<Option<String>>,
    /// Wann gelöscht wurde, nach der Uhr dort.
    pub deleted_at: i64,
    /// Wie `ConflictView.seen`.
    pub seen: String,
}

/// Etwas, das der Nutzer erfahren soll; kommt einmal.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SyncNotice {
    pub kind: SyncNoticeKind,
    /// `null` nur bei `mailTurnedOff`.
    pub object: Option<SyncObject>,
    /// Kann leer sein.
    pub title: String,
    /// Wer es bearbeitet (`restoredFromTrash`), endgültig gelöscht (`question`) bzw. den Mail-Eingang hier
    /// ausgeschaltet hat (`mailTurnedOff`); `null`: dieses Gerät.
    pub device: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SyncNoticeKind {
    /// Eine Bearbeitung von dort hat es aus dem Papierkorb geholt.
    RestoredFromTrash,
    /// Eine neue Löschfrage.
    Question,
    /// Ein anderes Gerät hat den Mail-Eingang hier ausgeschaltet.
    MailTurnedOff,
}

/// Namen der Geräte, wie sie gerade heißen.
pub(super) struct Names {
    own: String,
    peers: Vec<SyncPeer>,
}

impl Names {
    pub(super) fn read(s: &Store) -> Result<Names> {
        Ok(Names {
            own: s.device_id().to_string(),
            peers: s.sync_peers()?,
        })
    }

    /// `None`: dieses Gerät. Entfernte und nur über ein drittes bekannte haben keinen Namen.
    pub(super) fn of(&self, id: &str) -> Option<String> {
        if id == self.own {
            return None;
        }
        let peer = self.peers.iter().find(|p| p.device_id == id);
        let name = peer.map(|p| p.name.trim()).filter(|n| !n.is_empty());
        Some(name.map_or_else(unknown_device, str::to_string))
    }
}

/// Passt in „Auf {device} geändert“.
fn unknown_device() -> String {
    tr!("einem anderen Gerät", "another device")
}

pub fn conflicts(s: &Store, object_id: Option<&str>) -> Result<Vec<SyncConflictView>> {
    let open = s.conflict_views(object_id)?;
    if open.is_empty() {
        return Ok(Vec::new());
    }
    let names = Names::read(s)?;
    let side = |side: ConflictSide| ConflictSideView {
        uid: side.uid,
        device: names.of(&side.device),
        at: side.at,
        current: side.current,
        block: side.block,
        text: side.text,
    };
    let view = |v: ConflictView| SyncConflictView {
        conflict: v.conflict,
        title: v.title,
        sides: v.sides.into_iter().map(side).collect(),
        more: v.more.into_iter().map(side).collect(),
        fields: v.fields,
        seen: v.seen,
    };
    Ok(open.into_iter().map(view).collect())
}

pub fn questions(s: &Store) -> Result<Vec<SyncQuestionView>> {
    let open = s.question_views()?;
    if open.is_empty() {
        return Ok(Vec::new());
    }
    let names = Names::read(s)?;
    let view = |v: QuestionView| {
        let edited_by: BTreeSet<_> = v.question.edited_by.iter().map(|d| names.of(d)).collect();
        SyncQuestionView {
            deleted_by: names.of(&v.question.deleted_by),
            edited_by: edited_by.into_iter().collect(),
            question: v.question,
            deleted_at: v.deleted_at,
            seen: v.seen,
        }
    };
    Ok(open.into_iter().map(view).collect())
}

/// Woher das eben Übernommene kam; `None`: aus einem anderen Fenster dieses Geräts.
pub fn adopted_from(s: &Store, object: &SyncObject, over: &AdoptedOver) -> Result<Option<String>> {
    match s.last_foreign_device(object, over)? {
        Some(device) => Ok(Names::read(s)?.of(&device)),
        None => Ok(None),
    }
}

/// Für `asked` in [`notices`], bevor der Knoten startet: Diese Fragen stehen schon in der Liste.
pub fn open_questions(s: &Store) -> Result<BTreeSet<String>> {
    let open = s.purge_questions()?;
    Ok(open.into_iter().map(|q| q.deletion_uid).collect())
}

/// Was nach dem Einspielen zu melden ist: `restored` und Löschfragen, die nicht in `asked` stehen; danach tun sie es.
/// Scheitert das Lesen, bleibt `asked`, wie es war.
pub fn notices(
    s: &Store,
    restored: &[SyncObject],
    asked: &mut BTreeSet<String>,
) -> Result<Vec<SyncNotice>> {
    let open = s.purge_questions()?;
    let now = open.iter().map(|q| q.deletion_uid.clone()).collect();
    let new = open
        .into_iter()
        .filter(|q| !asked.contains(&q.deletion_uid));
    let new: Vec<PurgeQuestion> = new.collect();
    if restored.is_empty() && new.is_empty() {
        *asked = now;
        return Ok(Vec::new());
    }
    let names = Names::read(s)?;
    let mut out = Vec::new();
    for object in restored {
        // Seit dem Einspielen kann es wieder weg sein.
        let title = match object {
            SyncObject::Document(id) => s.get_meta(id).map(|m| (m.title, m.deleted_at)),
            SyncObject::Person(id) => s.get_person(id).map(|p| (p.display_name, p.deleted_at)),
        };
        let title = match title {
            Ok((title, None)) => title,
            Ok(_) | Err(Error::NotFound(_)) => continue,
            Err(e) => return Err(e),
        };
        let device = s.restored_by(object)?;
        out.push(SyncNotice {
            kind: SyncNoticeKind::RestoredFromTrash,
            object: Some(object.clone()),
            title,
            device: device.map_or_else(|| Some(unknown_device()), |d| names.of(&d)),
        });
    }
    out.extend(new.into_iter().map(|q| SyncNotice {
        kind: SyncNoticeKind::Question,
        device: names.of(&q.deleted_by),
        object: Some(q.target),
        title: q.title,
    }));
    *asked = now;
    Ok(out)
}

/// Meldung, dass der Mail-Eingang hier ausgeschaltet wurde. Er ist es schon: Kein Fehler darf sie verhindern.
pub fn mail_turned_off(s: &Store) -> SyncNotice {
    let by = || {
        let id = s.mail_set_by()?.unwrap_or_default();
        Ok::<_, Error>(Names::read(s)?.of(&id))
    };
    SyncNotice {
        kind: SyncNoticeKind::MailTurnedOff,
        object: None,
        title: String::new(),
        device: by().unwrap_or_else(|_| Some(unknown_device())),
    }
}
