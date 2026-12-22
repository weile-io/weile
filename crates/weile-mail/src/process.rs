//! Ein Abruf: Posteingang durchgehen, erlaubte Mails importieren, alle wegsortieren.
//!
//! Getrennt vom IMAP-Protokoll ([`Inbox`]), damit sich die Entscheidungen ohne Server prüfen lassen.

use std::path::Path;
use std::sync::Mutex;

use weile_core::{tr, Store};

use crate::config::{MailConfig, Rejected, MAX_REJECTED};
use crate::{note, parse};

/// Größte Mail, die importiert wird (Anhänge eingeschlossen, vor der Dekodierung).
pub const MAX_MAIL_BYTES: u32 = 50 * 1024 * 1024;
/// Höchstens so viele Mails je Abruf; der Rest kommt beim nächsten.
pub const MAX_PER_RUN: usize = 50;

/// Eine Mail im Posteingang, bevor sie ganz geladen ist.
#[derive(Debug, Clone)]
pub struct Summary {
    pub uid: u32,
    pub size: Option<u32>,
    /// Eingang beim Server (ms UTC).
    pub received: Option<i64>,
    /// `BODY.PEEK[HEADER]`.
    pub header: Vec<u8>,
}

/// Wohin eine Mail nach dem Abruf kommt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// Ist eine Notiz geworden.
    Imported,
    /// Wird nicht importiert (Absender nicht erlaubt, zu groß, unlesbar).
    Rejected,
}

/// Was ein Posteingang können muss.
#[allow(async_fn_in_trait)]
pub trait Inbox {
    /// Mails im Posteingang, älteste zuerst.
    async fn list(&mut self) -> Result<Vec<Summary>, String>;
    /// Die ganze Mail, ohne sie als gelesen zu markieren.
    async fn fetch(&mut self, uid: u32) -> Result<Vec<u8>, String>;
    /// Aus dem Posteingang in den Ordner für `target` verschieben.
    async fn move_to(&mut self, uid: u32, target: Target) -> Result<(), String>;
}

/// Ergebnis eines Abrufs.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Report {
    /// Angelegte Notizen.
    pub imported: Vec<String>,
    pub rejected: Vec<Rejected>,
    /// Mails, die schon importiert waren (nur noch verschoben).
    pub already: usize,
    /// Mails, die beim nächsten Abruf drankommen (über [`MAX_PER_RUN`]).
    pub deferred: usize,
}

/// Darf diese Mail eine Notiz werden? `Err` mit dem Grund, wenn nicht.
pub fn decide(config: &MailConfig, head: &parse::Head, size: Option<u32>) -> Result<(), String> {
    if head.from.is_empty() {
        return Err(tr!("kein Absender", "no sender"));
    }
    if let Some(bad) = head.from.iter().find(|a| !config.allows(a)) {
        return Err(tr!(
            "Absender {bad} nicht erlaubt",
            "sender {bad} not allowed"
        ));
    }
    if head.dmarc_fail {
        return Err(tr!(
            "Absender vermutlich gefälscht (DMARC fehlgeschlagen)",
            "sender probably forged (DMARC failed)"
        ));
    }
    if size.is_some_and(|s| s > MAX_MAIL_BYTES) {
        return Err(tr!(
            "größer als {} MB",
            "larger than {} MB",
            MAX_MAIL_BYTES / 1024 / 1024
        ));
    }
    Ok(())
}

fn lock(store: &Mutex<Store>) -> Result<std::sync::MutexGuard<'_, Store>, String> {
    store
        .lock()
        .map_err(|_| tr!("Datenbank gesperrt", "Database locked"))
}

/// Geht den Posteingang durch. Bricht beim ersten Fehler des Servers ab; was bis dahin
/// importiert ist, bleibt (und wird beim nächsten Mal nicht doppelt angelegt).
pub async fn run<I: Inbox>(
    inbox: &mut I,
    store: &Mutex<Store>,
    config: &MailConfig,
    tz: &str,
    now: impl Fn() -> i64,
) -> Result<Report, (Report, String)> {
    let mut report = Report::default();
    let mut list = match inbox.list().await {
        Ok(l) => l,
        Err(e) => return Err((report, e)),
    };
    list.sort_by_key(|s| s.uid);
    if list.len() > MAX_PER_RUN {
        report.deferred = list.len() - MAX_PER_RUN;
        list.truncate(MAX_PER_RUN);
    }
    for s in list {
        let head = parse::head(&s.header);
        let decision = match &head {
            Some(h) => decide(config, h, s.size),
            None => Err(tr!("Kopf unlesbar", "header unreadable")),
        };
        if let Err(reason) = decision {
            let sender = head
                .as_ref()
                .map(|h| h.from_display.clone())
                .unwrap_or_default();
            if let Err(e) = inbox.move_to(s.uid, Target::Rejected).await {
                return Err((report, e));
            }
            if report.rejected.len() < MAX_REJECTED {
                report.rejected.push(Rejected { sender, reason });
            }
            continue;
        }
        let head = head.expect("geprüft");
        let looked = lock(store).and_then(|s| {
            let known = s.mail_import(&head.key).map_err(|e| e.to_string())?;
            let dir = s.attachments_dir().map(Path::to_path_buf);
            Ok((known, dir.map_err(|e| e.to_string())))
        });
        let (known, attachments) = match looked {
            Ok(l) => l,
            Err(e) => return Err((report, e)),
        };
        if known.is_some() {
            report.already += 1;
            if let Err(e) = inbox.move_to(s.uid, Target::Imported).await {
                return Err((report, e));
            }
            continue;
        }
        let raw = match inbox.fetch(s.uid).await {
            Ok(r) => r,
            Err(e) => return Err((report, e)),
        };
        let Some(mut mail) = parse::incoming(&raw) else {
            if let Err(e) = inbox.move_to(s.uid, Target::Rejected).await {
                return Err((report, e));
            }
            report.rejected.push(Rejected {
                sender: head.from_display.clone(),
                reason: tr!("Mail unlesbar", "mail unreadable"),
            });
            continue;
        };
        // Derselbe Schlüssel wie bei der Prüfung oben, sonst könnte eine Mail doppelt kommen.
        mail.head.key = head.key.clone();
        // Der Kopf der ganzen Mail muss dieselbe Entscheidung ergeben (der Server könnte beim
        // zweiten Abruf etwas anderes liefern).
        if let Err(reason) = decide(config, &mail.head, Some(raw.len() as u32)) {
            if let Err(e) = inbox.move_to(s.uid, Target::Rejected).await {
                return Err((report, e));
            }
            report.rejected.push(Rejected {
                sender: mail.head.from_display.clone(),
                reason,
            });
            continue;
        }
        // Anhänge schreiben, solange die Bibliothek frei ist; darunter nur noch eintragen.
        let files = if mail.files.is_empty() {
            Ok(Vec::new())
        } else {
            attachments.and_then(|dir| note::write_files(&dir, &mail).map_err(|e| e.to_string()))
        };
        let created = files.and_then(|files| {
            note::create_note(&mut *lock(store)?, &mail, files, s.received, tz, now())
                .map_err(|e| e.to_string())
        });
        match created {
            Ok(meta) => report.imported.push(meta.id),
            Err(e) => {
                return Err((
                    report,
                    tr!(
                        "Notiz aus Mail von {} nicht angelegt: {e}",
                        "Note from mail by {} not created: {e}",
                        mail.head.from_display
                    ),
                ))
            }
        }
        if let Err(e) = inbox.move_to(s.uid, Target::Imported).await {
            return Err((report, e));
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct FakeInbox {
        mails: Vec<(u32, String)>,
        moved: Vec<(u32, Target)>,
        fail_move: bool,
        sizes: HashMap<u32, u32>,
        /// Läuft beim Laden jeder Mail.
        on_fetch: Option<Box<dyn Fn()>>,
    }

    impl Inbox for FakeInbox {
        async fn list(&mut self) -> Result<Vec<Summary>, String> {
            Ok(self
                .mails
                .iter()
                .rev()
                .map(|(uid, raw)| Summary {
                    uid: *uid,
                    size: Some(*self.sizes.get(uid).unwrap_or(&(raw.len() as u32))),
                    received: None,
                    header: raw.split("\r\n\r\n").next().unwrap().as_bytes().to_vec(),
                })
                .collect())
        }
        async fn fetch(&mut self, uid: u32) -> Result<Vec<u8>, String> {
            if let Some(f) = &self.on_fetch {
                f();
            }
            Ok(self
                .mails
                .iter()
                .find(|(u, _)| *u == uid)
                .unwrap()
                .1
                .as_bytes()
                .to_vec())
        }
        async fn move_to(&mut self, uid: u32, target: Target) -> Result<(), String> {
            if self.fail_move {
                return Err("move failed".into());
            }
            self.moved.push((uid, target));
            Ok(())
        }
    }

    fn raw(from: &str, id: &str) -> String {
        format!("From: {from}\r\nSubject: S {id}\r\nMessage-ID: <{id}@x>\r\n\r\nText {id}\r\n")
    }

    fn config() -> MailConfig {
        MailConfig {
            enabled: true,
            host: "imap.example.org".into(),
            port: 993,
            username: "u".into(),
            allowed_senders: vec!["me@example.org".into(), "partner@example.net".into()],
        }
    }

    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(f)
    }

    #[test]
    fn imports_allowed_and_rejects_others_oldest_first() {
        let store = Mutex::new(Store::open_in_memory().unwrap());
        let mut inbox = FakeInbox {
            mails: vec![
                (1, raw("me@example.org", "a")),
                (2, raw("Spam <spam@evil.example>", "b")),
                (3, raw("Partner@Example.net", "c")),
            ],
            ..Default::default()
        };
        let report = block_on(run(&mut inbox, &store, &config(), "UTC", || 1_000)).unwrap();
        assert_eq!(report.imported.len(), 2);
        assert_eq!(report.rejected.len(), 1);
        assert!(report.rejected[0].sender.contains("spam@evil.example"));
        assert_eq!(
            inbox.moved,
            [
                (1, Target::Imported),
                (2, Target::Rejected),
                (3, Target::Imported)
            ]
        );
        let s = store.lock().unwrap();
        let titles: Vec<String> = report
            .imported
            .iter()
            .map(|id| s.get_meta(id).unwrap().title)
            .collect();
        assert_eq!(titles, ["S a", "S c"]);
    }

    #[test]
    fn failed_move_does_not_duplicate_on_next_run() {
        let store = Mutex::new(Store::open_in_memory().unwrap());
        let mut inbox = FakeInbox {
            mails: vec![(1, raw("me@example.org", "a"))],
            fail_move: true,
            ..Default::default()
        };
        let (report, err) =
            block_on(run(&mut inbox, &store, &config(), "UTC", || 1_000)).unwrap_err();
        assert_eq!(report.imported.len(), 1, "Notiz ist da");
        assert_eq!(err, "move failed");
        inbox.fail_move = false;
        let report = block_on(run(&mut inbox, &store, &config(), "UTC", || 2_000)).unwrap();
        assert!(report.imported.is_empty());
        assert_eq!(report.already, 1);
        assert_eq!(inbox.moved, [(1, Target::Imported)]);
        assert_eq!(store.lock().unwrap().mail_import_count().unwrap(), 1);
    }

    #[test]
    fn too_large_and_forged_are_rejected() {
        let store = Mutex::new(Store::open_in_memory().unwrap());
        let forged = raw("me@example.org", "f").replace(
            "Subject",
            "Authentication-Results: mx.example.org; dmarc=fail\r\nSubject",
        );
        let mut inbox = FakeInbox {
            mails: vec![(1, raw("me@example.org", "big")), (2, forged)],
            sizes: HashMap::from([(1, MAX_MAIL_BYTES + 1)]),
            ..Default::default()
        };
        let report = block_on(run(&mut inbox, &store, &config(), "UTC", || 1_000)).unwrap();
        assert!(report.imported.is_empty());
        assert_eq!(report.rejected.len(), 2);
        assert!(report.rejected[1].reason.contains("DMARC"));
    }

    /// Anhänge werden gehasht und geschrieben, ohne dass die Bibliothek dafür frei sein muss: Hier
    /// hält sie jemand vom Laden der Mail an fest, bis die Datei daliegt.
    #[test]
    fn attachments_are_written_without_the_library() {
        use std::sync::{mpsc, Arc};
        use std::time::{Duration, Instant};
        let dir = std::env::temp_dir().join(format!("weile-mail-{}", uuid::Uuid::now_v7()));
        let store = Store::open_in_memory()
            .unwrap()
            .with_attachments_dir(dir.clone());
        let store = Arc::new(Mutex::new(store));
        let (seen_tx, seen) = mpsc::channel();
        let (st, parts) = (store.clone(), dir.join(".part"));
        let hold = move || {
            let (st, parts, seen) = (st.clone(), parts.clone(), seen_tx.clone());
            let (held_tx, held) = mpsc::channel();
            std::thread::spawn(move || {
                let guard = st.lock().unwrap();
                held_tx.send(()).unwrap();
                let start = Instant::now();
                let there = || std::fs::read_dir(&parts).is_ok_and(|mut d| d.next().is_some());
                while !there() && start.elapsed() < Duration::from_secs(20) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                seen.send(there()).unwrap();
                drop(guard);
            });
            held.recv().unwrap();
        };
        let mail = "From: me@example.org\r\nSubject: S\r\nMessage-ID: <f@x>\r\n\
             MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"b\"\r\n\r\n\
             --b\r\nContent-Type: text/plain\r\n\r\nText\r\n\
             --b\r\nContent-Type: application/pdf; name=\"a.pdf\"\r\n\
             Content-Disposition: attachment; filename=\"a.pdf\"\r\n\r\n%PDF-1.4 x\r\n--b--\r\n";
        let mut inbox = FakeInbox {
            mails: vec![(1, mail.into())],
            on_fetch: Some(Box::new(hold)),
            ..Default::default()
        };
        let report = block_on(run(&mut inbox, &store, &config(), "UTC", || 1_000)).unwrap();
        assert!(
            seen.recv().unwrap(),
            "Datei erst unter der Sperre geschrieben"
        );
        let s = store.lock().unwrap();
        let blocks = s.get_document(&report.imported[0]).unwrap().blocks;
        let url = blocks.iter().find_map(|b| b.props["url"].as_str());
        let hash = weile_core::attachments::hash_of_url(url.unwrap()).unwrap();
        let path = s.attachment_path(hash).unwrap().1;
        assert_eq!(std::fs::read(path).unwrap(), b"%PDF-1.4 x");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn caps_mails_per_run() {
        let store = Mutex::new(Store::open_in_memory().unwrap());
        let mut inbox = FakeInbox {
            mails: (1..=(MAX_PER_RUN as u32 + 3))
                .map(|i| (i, raw("me@example.org", &i.to_string())))
                .collect(),
            ..Default::default()
        };
        let report = block_on(run(&mut inbox, &store, &config(), "UTC", || 1_000)).unwrap();
        assert_eq!(report.imported.len(), MAX_PER_RUN);
        assert_eq!(report.deferred, 3);
        assert_eq!(inbox.moved.first(), Some(&(1, Target::Imported)));
    }
}
