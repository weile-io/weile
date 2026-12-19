//! IMAP über TLS: anmelden, Posteingang lesen, Mails in die Ordner von Weile verschieben.
//!
//! Nur implizites TLS (Port 993, RFC 8314); Zertifikate prüft das System
//! (`rustls-platform-verifier` mit aws-lc-rs, wie reqwest beim Kalender-Abruf).

use std::sync::Arc;
use std::time::Duration;

use async_imap::types::Fetch;
use async_imap::{Client, Session};
use futures::TryStreamExt;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;
use weile_core::tr;

use crate::process::{Inbox, Summary, Target};

/// Ordner für importierte Mails (wird angelegt, falls nötig).
pub const IMPORTED_FOLDER: &str = "Weile-Imported";
/// Ordner für Mails, die nicht importiert wurden.
pub const REJECTED_FOLDER: &str = "Weile-Rejected";
const INBOX: &str = "INBOX";
/// Zeitlimit je Schritt (Verbindung, Anmeldung, einzelner Befehl).
pub const TIMEOUT: Duration = Duration::from_secs(60);

/// Zugangsdaten für eine Verbindung.
pub struct Account<'a> {
    pub host: &'a str,
    pub port: u16,
    pub username: &'a str,
    pub password: &'a str,
}

/// Verbindung, angemeldet, Posteingang ausgewählt.
pub struct ImapInbox<T: AsyncRead + AsyncWrite + Unpin + std::fmt::Debug + Send> {
    session: Session<T>,
    can_move: bool,
    can_uid_expunge: bool,
    /// Tatsächliche Namen der Ordner (mit Präfix `INBOX.` auf manchen Servern).
    folders: Option<(String, String)>,
    exists: u32,
}

async fn timed<T, E: std::fmt::Display>(
    what: &str,
    f: impl std::future::Future<Output = Result<T, E>>,
) -> Result<T, String> {
    match tokio::time::timeout(TIMEOUT, f).await {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(format!("{what}: {e}")),
        Err(_) => Err(tr!("{what}: Zeitüberschreitung", "{what}: timeout")),
    }
}

fn tls_config() -> Result<rustls::ClientConfig, String> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier =
        rustls_platform_verifier::Verifier::new(provider.clone()).map_err(|e| e.to_string())?;
    Ok(rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth())
}

/// Baut die TLS-Verbindung auf und meldet sich an.
pub async fn connect(account: &Account<'_>) -> Result<ImapInbox<TlsStream<TcpStream>>, String> {
    let server = tr!("Server {}", "Server {}", account.host);
    let tcp = timed(&server, TcpStream::connect((account.host, account.port)))
        .await
        .map_err(|e| {
            tr!(
                "{e} – Servername und Port prüfen (IMAP über TLS, meist 993)",
                "{e} – check server name and port (IMAP over TLS, usually 993)"
            )
        })?;
    let name = rustls::pki_types::ServerName::try_from(account.host.to_string())
        .map_err(|e| format!("{server}: {e}"))?;
    let tls = tokio_rustls::TlsConnector::from(Arc::new(tls_config()?));
    let stream = timed(
        &tr!("TLS mit {}", "TLS with {}", account.host),
        tls.connect(name, tcp),
    )
    .await?;
    login(stream, account.username, account.password).await
}

/// Begrüßung lesen, anmelden, Fähigkeiten prüfen, Posteingang auswählen.
pub async fn login<T>(stream: T, username: &str, password: &str) -> Result<ImapInbox<T>, String>
where
    T: AsyncRead + AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    let mut client = Client::new(stream);
    let greeting = timed(
        &tr!("Begrüßung des Servers", "Server greeting"),
        client.read_response(),
    )
    .await?;
    if greeting.is_none() {
        return Err(tr!(
            "Der Server hat die Verbindung sofort beendet",
            "The server closed the connection right away"
        ));
    }
    let session = match tokio::time::timeout(TIMEOUT, client.login(username, password)).await {
        Ok(Ok(s)) => s,
        Ok(Err((async_imap::error::Error::No(_), _))) => {
            return Err(tr!(
                "Anmeldung abgelehnt – Benutzername und Passwort prüfen (manche Anbieter verlangen ein App-Passwort)",
                "Sign-in refused – check username and password (some providers require an app password)"
            ))
        }
        Ok(Err((e, _))) => {
            return Err(tr!("Anmeldung fehlgeschlagen: {e}", "Sign-in failed: {e}"))
        }
        Err(_) => return Err(tr!("Anmeldung: Zeitüberschreitung", "Sign-in: timeout")),
    };
    let mut inbox = ImapInbox {
        session,
        can_move: false,
        can_uid_expunge: false,
        folders: None,
        exists: 0,
    };
    let caps = timed("CAPABILITY", inbox.session.capabilities()).await?;
    inbox.can_move = caps.has_str("MOVE");
    inbox.can_uid_expunge = caps.has_str("UIDPLUS");
    let mailbox = timed("SELECT INBOX", inbox.session.select(INBOX)).await?;
    inbox.exists = mailbox.exists;
    Ok(inbox)
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

impl<T: AsyncRead + AsyncWrite + Unpin + std::fmt::Debug + Send> ImapInbox<T> {
    /// Mails im Posteingang beim Auswählen.
    pub fn exists(&self) -> u32 {
        self.exists
    }

    /// Abmelden; Fehler dabei sind egal.
    pub async fn logout(mut self) {
        let _ = tokio::time::timeout(Duration::from_secs(5), self.session.logout()).await;
    }

    /// Gibt es den Ordner (genau so benannt)?
    async fn folder_exists(&mut self, name: &str) -> Result<bool, String> {
        let names: Vec<_> = timed("LIST", async {
            self.session
                .list(Some(""), Some(&quote(name)))
                .await?
                .try_collect::<Vec<_>>()
                .await
        })
        .await?;
        Ok(names.iter().any(|n| n.name() == name))
    }

    /// Trennzeichen der Ordnerhierarchie (`.` oder `/`), falls der Server eins nennt.
    async fn delimiter(&mut self) -> Result<Option<String>, String> {
        let names: Vec<_> = timed("LIST", async {
            self.session
                .list(Some(""), Some("\"\""))
                .await?
                .try_collect::<Vec<_>>()
                .await
        })
        .await?;
        Ok(names
            .first()
            .and_then(|n| n.delimiter().map(str::to_string)))
    }

    /// Findet oder legt einen Ordner an. Manche Server (Dovecot mit Namensraum `INBOX.`) erlauben
    /// Ordner nur unterhalb des Posteingangs.
    async fn ensure_folder(&mut self, base: &str) -> Result<String, String> {
        let delimiter = self.delimiter().await?;
        let mut candidates = vec![base.to_string()];
        if let Some(d) = &delimiter {
            candidates.push(format!("{INBOX}{d}{base}"));
        }
        for c in &candidates {
            if self.folder_exists(c).await? {
                return Ok(c.clone());
            }
        }
        let mut last = String::new();
        for c in &candidates {
            match timed("CREATE", self.session.create(c)).await {
                Ok(()) => {
                    let _ = timed("SUBSCRIBE", self.session.subscribe(c)).await;
                    return Ok(c.clone());
                }
                Err(e) => last = e,
            }
        }
        Err(tr!(
            "Ordner {base} ließ sich nicht anlegen: {last}",
            "Could not create folder {base}: {last}"
        ))
    }

    async fn folders(&mut self) -> Result<(String, String), String> {
        if let Some(f) = &self.folders {
            return Ok(f.clone());
        }
        let imported = self.ensure_folder(IMPORTED_FOLDER).await?;
        let rejected = self.ensure_folder(REJECTED_FOLDER).await?;
        let f = (imported, rejected);
        self.folders = Some(f.clone());
        Ok(f)
    }
}

fn summary(f: &Fetch) -> Option<Summary> {
    Some(Summary {
        uid: f.uid?,
        size: f.size,
        received: f.internal_date().map(|d| d.timestamp_millis()),
        header: f.header().map(<[u8]>::to_vec).unwrap_or_default(),
    })
}

impl<T: AsyncRead + AsyncWrite + Unpin + std::fmt::Debug + Send> Inbox for ImapInbox<T> {
    async fn list(&mut self) -> Result<Vec<Summary>, String> {
        if self.exists == 0 {
            return Ok(Vec::new());
        }
        let fetches: Vec<Fetch> = timed("FETCH", async {
            self.session
                .fetch("1:*", "(UID RFC822.SIZE INTERNALDATE BODY.PEEK[HEADER])")
                .await?
                .try_collect::<Vec<_>>()
                .await
        })
        .await?;
        Ok(fetches.iter().filter_map(summary).collect())
    }

    async fn fetch(&mut self, uid: u32) -> Result<Vec<u8>, String> {
        let fetches: Vec<Fetch> = timed("FETCH", async {
            self.session
                .uid_fetch(uid.to_string(), "(UID BODY.PEEK[])")
                .await?
                .try_collect::<Vec<_>>()
                .await
        })
        .await?;
        fetches
            .iter()
            .find(|f| f.uid == Some(uid))
            .and_then(|f| f.body())
            .map(<[u8]>::to_vec)
            .ok_or_else(|| {
                tr!(
                    "Mail {uid} ist nicht mehr auf dem Server",
                    "Mail {uid} is no longer on the server"
                )
            })
    }

    async fn move_to(&mut self, uid: u32, target: Target) -> Result<(), String> {
        let (imported, rejected) = self.folders().await?;
        let folder = match target {
            Target::Imported => imported,
            Target::Rejected => rejected,
        };
        let set = uid.to_string();
        if self.can_move {
            return timed("MOVE", self.session.uid_mv(&set, &folder)).await;
        }
        // Ohne MOVE (RFC 6851): kopieren, als gelöscht markieren, entfernen.
        timed("COPY", self.session.uid_copy(&set, &folder)).await?;
        timed("STORE", async {
            self.session
                .uid_store(&set, "+FLAGS.SILENT (\\Deleted)")
                .await?
                .try_collect::<Vec<_>>()
                .await
        })
        .await?;
        if self.can_uid_expunge {
            timed("EXPUNGE", async {
                self.session
                    .uid_expunge(&set)
                    .await?
                    .try_collect::<Vec<_>>()
                    .await
            })
            .await?;
        } else {
            timed("EXPUNGE", async {
                self.session.expunge().await?.try_collect::<Vec<_>>().await
            })
            .await?;
        }
        Ok(())
    }
}
