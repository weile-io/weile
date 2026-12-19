//! IMAP gegen einen nachgebauten Server (über eine Pipe im Speicher, ohne Netz und TLS).

use std::sync::{Arc, Mutex};

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use weile_core::Store;
use weile_mail::imap::{login, IMPORTED_FOLDER, REJECTED_FOLDER};
use weile_mail::process::run;
use weile_mail::MailConfig;

struct Fake {
    mails: Vec<(u32, String)>,
    can_move: bool,
    /// Ordner, die der Server schon hat.
    folders: Vec<String>,
    /// Alle Befehle ohne Tag, in Reihenfolge.
    log: Vec<String>,
}

fn literal(bytes: &str) -> String {
    format!("{{{}}}\r\n{}", bytes.len(), bytes)
}

fn header_of(raw: &str) -> String {
    let end = raw.find("\r\n\r\n").map(|i| i + 4).unwrap_or(raw.len());
    raw[..end].to_string()
}

async fn serve(stream: tokio::io::DuplexStream, fake: Arc<Mutex<Fake>>) {
    let (r, mut w) = tokio::io::split(stream);
    let mut r = BufReader::new(r);
    w.write_all(b"* OK fake ready\r\n").await.unwrap();
    let mut line = String::new();
    loop {
        line.clear();
        if r.read_line(&mut line).await.unwrap() == 0 {
            return;
        }
        let l = line.trim_end().to_string();
        let (tag, cmd) = l.split_once(' ').unwrap();
        let upper = cmd.to_ascii_uppercase();
        fake.lock().unwrap().log.push(cmd.to_string());
        let mut out = String::new();
        let ok = format!("{tag} OK done\r\n");
        if upper.starts_with("LOGIN") {
            if cmd.contains("\"geheim\"") {
                out.push_str(&ok);
            } else {
                out.push_str(&format!("{tag} NO [AUTHENTICATIONFAILED] nope\r\n"));
            }
        } else if upper.starts_with("CAPABILITY") {
            let mv = if fake.lock().unwrap().can_move {
                " MOVE"
            } else {
                ""
            };
            out.push_str(&format!("* CAPABILITY IMAP4rev1 UIDPLUS{mv}\r\n{ok}"));
        } else if upper.starts_with("SELECT") {
            let n = fake.lock().unwrap().mails.len();
            out.push_str(&format!(
                "* {n} EXISTS\r\n* FLAGS (\\Seen \\Deleted)\r\n{tag} OK [READ-WRITE] selected\r\n"
            ));
        } else if upper.starts_with("FETCH 1:*") {
            let f = fake.lock().unwrap();
            for (i, (uid, raw)) in f.mails.iter().enumerate() {
                out.push_str(&format!(
                    "* {} FETCH (UID {uid} RFC822.SIZE {} INTERNALDATE \"19-Dec-2026 10:15:00 +0100\" BODY[HEADER] {})\r\n",
                    i + 1,
                    raw.len(),
                    literal(&header_of(raw))
                ));
            }
            out.push_str(&ok);
        } else if upper.starts_with("UID FETCH") {
            let uid: u32 = cmd.split(' ').nth(2).unwrap().parse().unwrap();
            let f = fake.lock().unwrap();
            let (i, (_, raw)) = f
                .mails
                .iter()
                .enumerate()
                .find(|(_, (u, _))| *u == uid)
                .unwrap();
            out.push_str(&format!(
                "* {} FETCH (UID {uid} BODY[] {})\r\n{ok}",
                i + 1,
                literal(raw)
            ));
        } else if upper.starts_with("LIST") {
            let f = fake.lock().unwrap();
            if cmd.ends_with("\"\" \"\"") {
                out.push_str("* LIST (\\Noselect) \".\" \"\"\r\n");
            } else {
                for name in &f.folders {
                    if cmd.ends_with(&format!("\"{name}\"")) {
                        out.push_str(&format!("* LIST () \".\" \"{name}\"\r\n"));
                    }
                }
            }
            out.push_str(&ok);
        } else if upper.starts_with("CREATE") {
            let name = cmd.split('"').nth(1).unwrap().to_string();
            // Wie Dovecot mit Namensraum: nur unterhalb von INBOX.
            if name.starts_with("INBOX.") {
                fake.lock().unwrap().folders.push(name);
                out.push_str(&ok);
            } else {
                out.push_str(&format!("{tag} NO [CANNOT] use INBOX. prefix\r\n"));
            }
        } else if upper.starts_with("UID MOVE")
            || upper.starts_with("UID EXPUNGE")
            || upper.starts_with("UID COPY")
        {
            if upper.starts_with("UID MOVE") || upper.starts_with("UID EXPUNGE") {
                let uid: u32 = cmd.split(' ').nth(2).unwrap().parse().unwrap();
                fake.lock().unwrap().mails.retain(|(u, _)| *u != uid);
            }
            out.push_str(&ok);
        } else if upper.starts_with("LOGOUT") {
            out.push_str(&format!("* BYE bye\r\n{ok}"));
            w.write_all(out.as_bytes()).await.unwrap();
            return;
        } else {
            // SUBSCRIBE, UID STORE …
            out.push_str(&ok);
        }
        w.write_all(out.as_bytes()).await.unwrap();
    }
}

fn mail(from: &str, id: &str) -> String {
    format!(
        "From: {from}\r\nSubject: Notiz {id}\r\nDate: Sat, 19 Dec 2026 09:00:00 +0100\r\nMessage-ID: <{id}@x>\r\n\r\nInhalt {id}\r\n"
    )
}

fn config() -> MailConfig {
    MailConfig {
        enabled: true,
        host: "imap.example.org".into(),
        port: 993,
        username: "u".into(),
        allowed_senders: vec!["me@example.org".into()],
    }
}

fn fake(can_move: bool) -> Arc<Mutex<Fake>> {
    Arc::new(Mutex::new(Fake {
        mails: vec![
            (7, mail("me@example.org", "a")),
            (9, mail("other@example.net", "b")),
        ],
        can_move,
        folders: Vec::new(),
        log: Vec::new(),
    }))
}

async fn round(can_move: bool) -> (Arc<Mutex<Fake>>, Mutex<Store>, weile_mail::Report) {
    let (client, server) = tokio::io::duplex(1 << 20);
    let f = fake(can_move);
    tokio::spawn(serve(server, f.clone()));
    let mut inbox = login(client, "u", "geheim").await.unwrap();
    let store = Mutex::new(Store::open_in_memory().unwrap());
    let report = run(&mut inbox, &store, &config(), "Europe/Berlin", || {
        1_800_000_000_000
    })
    .await
    .unwrap();
    inbox.logout().await;
    (f, store, report)
}

#[tokio::test]
async fn imports_and_moves_with_copy_store_expunge() {
    let (f, store, report) = round(false).await;
    assert_eq!(report.imported.len(), 1);
    assert_eq!(report.rejected.len(), 1);
    let meta = store.lock().unwrap().get_meta(&report.imported[0]).unwrap();
    assert_eq!(meta.title, "Notiz a");
    // Date: 09:00 +01:00 = 08:00 UTC.
    assert_eq!(meta.anchor_at, 1_797_667_200_000);
    let f = f.lock().unwrap();
    assert!(f.mails.is_empty(), "beide aus dem Posteingang");
    let imported = format!("INBOX.{IMPORTED_FOLDER}");
    let rejected = format!("INBOX.{REJECTED_FOLDER}");
    assert_eq!(f.folders, [imported.clone(), rejected.clone()]);
    let log = f.log.join("\n");
    assert!(log.contains(&format!("UID COPY 7 \"{imported}\"")), "{log}");
    assert!(
        log.contains("UID STORE 7 +FLAGS.SILENT (\\Deleted)"),
        "{log}"
    );
    assert!(log.contains("UID EXPUNGE 7"), "{log}");
    assert!(log.contains(&format!("UID COPY 9 \"{rejected}\"")), "{log}");
    assert!(
        !log.contains("UID FETCH 9"),
        "abgelehnte Mail nicht ganz laden: {log}"
    );
    assert!(
        log.contains("BODY.PEEK[]"),
        "nicht als gelesen markieren: {log}"
    );
}

#[tokio::test]
async fn uses_move_when_available() {
    let (f, _store, report) = round(true).await;
    assert_eq!(report.imported.len(), 1);
    let log = f.lock().unwrap().log.join("\n");
    assert!(
        log.contains(&format!("UID MOVE 7 \"INBOX.{IMPORTED_FOLDER}\"")),
        "{log}"
    );
    assert!(!log.contains("UID COPY"), "{log}");
}

#[tokio::test]
async fn wrong_password_is_explained() {
    let (client, server) = tokio::io::duplex(1 << 16);
    tokio::spawn(serve(server, fake(true)));
    let err = match login(client, "u", "falsch").await {
        Ok(_) => panic!("Anmeldung darf nicht klappen"),
        Err(e) => e,
    };
    assert!(
        err.contains("Passwort") || err.contains("password"),
        "{err}"
    );
}
