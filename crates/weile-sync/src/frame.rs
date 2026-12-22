//! Rahmen: 4 Byte Länge (Big Endian) + JSON (UTF-8), höchstens 16 MiB. Vor der Bestätigung der
//! Gegenstelle (Kopplung, Begrüßung, Abschied vor dem Austausch) gilt [`MAX_PRE_AUTH_FRAME`]
//! ([`read_small`]): Wer noch nicht als gekoppelt bestätigt ist, kann so keinen großen Puffer
//! belegen.
//!
//! Fehlerverhalten von `read_msg`: Länge über der Grenze → `Protocol` (der Rumpf wird nicht
//! gelesen, der Aufrufer schließt die Verbindung); kein gültiges JSON/keine bekannte Nachricht →
//! `Protocol`; Ende des Datenstroms vor oder im Rahmen → `Io` (`UnexpectedEof`).

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use weile_core::tr;

use crate::msg::Msg;
use crate::{Result, SyncError};

pub(crate) const MAX_FRAME: usize = 16 * 1024 * 1024;
/// Grenze für Rahmen vor der Bestätigung der Gegenstelle (64 KiB). Die Begrüßung trägt den
/// ganzen Versionsvektor (rund 50 Byte je Gerätekennung); jeder Beitritt und jedes Zurückspielen
/// fügt eine Kennung hinzu (U6). Über 1.000 Einträge sind praktisch nicht zu erreichen.
pub(crate) const MAX_PRE_AUTH_FRAME: usize = 64 * 1024;

pub(crate) async fn write_msg<W: AsyncWrite + Unpin>(w: &mut W, m: &Msg) -> Result<()> {
    write_frame(w, &encode(m)?).await
}

/// Rumpf einer Nachricht (JSON); größer als `MAX_FRAME` → `Protocol`. Mit `write_frame` lässt
/// sich die Größe prüfen, bevor gesendet wird.
pub(crate) fn encode(m: &Msg) -> Result<Vec<u8>> {
    let body = serde_json::to_vec(m).map_err(|e| {
        SyncError::Protocol(tr!(
            "Nachricht nicht darstellbar: {e}",
            "Message cannot be encoded: {e}"
        ))
    })?;
    if body.len() > MAX_FRAME {
        return Err(SyncError::Protocol(tr!(
            "Nachricht zu groß ({} Byte)",
            "Message too large ({} bytes)",
            body.len()
        )));
    }
    Ok(body)
}

/// Schreibt einen mit `encode` erzeugten Rumpf als Rahmen.
pub(crate) async fn write_frame<W: AsyncWrite + Unpin>(w: &mut W, body: &[u8]) -> Result<()> {
    debug_assert!(body.len() <= MAX_FRAME);
    w.write_all(&(body.len() as u32).to_be_bytes()).await?;
    w.write_all(body).await?;
    w.flush().await?;
    Ok(())
}

pub(crate) async fn read_msg<R: AsyncRead + Unpin>(r: &mut R) -> Result<Msg> {
    read_limited(r, MAX_FRAME).await
}

/// Wie [`read_msg`], aber höchstens [`MAX_PRE_AUTH_FRAME`] Byte (Kopplung, Begrüßung).
pub(crate) async fn read_small<R: AsyncRead + Unpin>(r: &mut R) -> Result<Msg> {
    read_limited(r, MAX_PRE_AUTH_FRAME).await
}

async fn read_limited<R: AsyncRead + Unpin>(r: &mut R, max: usize) -> Result<Msg> {
    let mut header = [0u8; 4];
    r.read_exact(&mut header).await?;
    let len = u32::from_be_bytes(header) as usize;
    if len > max {
        return Err(SyncError::Protocol(tr!(
            "Rahmen zu groß ({len} Byte)",
            "Frame too large ({len} bytes)"
        )));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body).await?;
    serde_json::from_slice(&body)
        // Die Meldung von serde kann Text der Gegenstelle enthalten.
        .map_err(|_| SyncError::Protocol(tr!("Ungültige Nachricht", "Invalid message")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::io::duplex;

    #[tokio::test]
    async fn frame_roundtrip() {
        let (mut a, mut b) = duplex(64 * 1024);
        let msgs = vec![
            Msg::Bye,
            Msg::DigestReq { bucket: 7 },
            Msg::FilesArrived {
                hashes: vec!["ab".into()],
            },
            Msg::DigestRoot {
                digest: weile_core::SyncDigest {
                    root: "r".into(),
                    buckets: vec!["b".into()],
                },
                vector: [("dev-a".to_string(), 3)].into(),
                reply: false,
                integrity: true,
                thorough: true,
            },
            Msg::RepairReq {
                keys: vec!["doc:x".into()],
            },
            Msg::Resync,
            Msg::ResyncDone,
            Msg::Ping,
            Msg::Leave,
            Msg::Left,
            Msg::AttReq {
                hash: "ab".into(),
                offset: 3,
            },
            Msg::Error {
                code: "ä€".into()
            },
        ];
        for m in &msgs {
            write_msg(&mut a, m).await.unwrap();
        }
        for m in &msgs {
            assert_eq!(&read_msg(&mut b).await.unwrap(), m);
            // `kind` nennt denselben Wert wie `t` im JSON.
            let v: serde_json::Value = serde_json::from_slice(&encode(m).unwrap()).unwrap();
            assert_eq!(v["t"], m.kind());
        }
    }

    /// Verschachtelte Tags (`t` in `Msg`, `p` in `PairMsg`), Begrüßung und Anhang-Stück.
    #[tokio::test]
    async fn frame_roundtrip_pair_hello_chunk() {
        use crate::hello::{Hello, PROTOCOL_VERSION};
        use crate::pairing::PairMsg;
        let (mut a, mut b) = duplex(64 * 1024);
        let msgs = vec![
            Msg::Pair(PairMsg::Commit { c: "ab".repeat(32) }),
            Msg::Pair(PairMsg::NonceA { n: "01".repeat(32) }),
            Msg::Pair(PairMsg::RevealB { n: "fe".repeat(32) }),
            Msg::Pair(PairMsg::Confirm { ok: true }),
            Msg::Hello(Hello {
                protocol: PROTOCOL_VERSION,
                schema_version: 18,
                app_version: "0.2.0".into(),
                library_id: Some("lib".into()),
                device_id: "d".into(),
                name: "Küche".into(),
                wall_ms: 5,
                vector: [("d".to_string(), 7)].into(),
                joining: false,
            }),
            Msg::AttChunk {
                hash: "h".into(),
                offset: 1 << 20,
                total: 3 << 20,
                data: "AAEC".into(),
            },
        ];
        for m in &msgs {
            write_msg(&mut a, m).await.unwrap();
        }
        for m in &msgs {
            assert_eq!(&read_msg(&mut b).await.unwrap(), m);
        }
        let json = serde_json::to_value(&msgs[3]).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"t": "pair", "p": "confirm", "ok": true})
        );
    }

    #[tokio::test]
    async fn oversized_frame_closes() {
        let (mut a, mut b) = duplex(64);
        a.write_all(&((MAX_FRAME as u32) + 1).to_be_bytes())
            .await
            .unwrap();
        // Kein Rumpf folgt; ein Lesen des Rumpfs würde hängen.
        let r = tokio::time::timeout(Duration::from_secs(2), read_msg(&mut b)).await;
        assert!(matches!(r, Ok(Err(SyncError::Protocol(_)))), "{r:?}");
    }

    /// Vor der Bestätigung (Kopplung, Begrüßung) gilt eine kleine Grenze: Ein größerer Rahmen
    /// endet sofort, ohne dass Platz für den Rumpf belegt oder auf ihn gewartet wird.
    #[tokio::test]
    async fn small_limit_before_confirmation() {
        let (mut a, mut b) = duplex(64);
        a.write_all(&((MAX_PRE_AUTH_FRAME as u32) + 1).to_be_bytes())
            .await
            .unwrap();
        let r = tokio::time::timeout(Duration::from_secs(2), read_small(&mut b)).await;
        assert!(matches!(r, Ok(Err(SyncError::Protocol(_)))), "{r:?}");
        // Bis zur Grenze geht es.
        let (mut a, mut b) = duplex(128 * 1024);
        let m = Msg::Error {
            code: "y".repeat(MAX_PRE_AUTH_FRAME - 64),
        };
        write_msg(&mut a, &m).await.unwrap();
        assert_eq!(read_small(&mut b).await.unwrap(), m);
    }

    #[tokio::test]
    async fn malformed_body_is_protocol_error() {
        let (mut a, mut b) = duplex(64);
        a.write_all(&3u32.to_be_bytes()).await.unwrap();
        a.write_all(b"{x}").await.unwrap();
        assert!(matches!(
            read_msg(&mut b).await,
            Err(SyncError::Protocol(_))
        ));
    }

    /// `vector` gehört zu jeder Bestätigung: Fehlte er still, räumte die Gegenstelle Anhänge auf,
    /// die hier noch gebraucht werden.
    #[tokio::test]
    async fn ack_without_vector_is_a_protocol_error() {
        for (body, ok) in [
            (r#"{"t":"ack","covers":{"d":3}}"#, false),
            (r#"{"t":"ack","covers":{"d":3},"vector":{"d":3}}"#, true),
        ] {
            let (mut a, mut b) = duplex(256);
            write_frame(&mut a, body.as_bytes()).await.unwrap();
            let r = read_msg(&mut b).await;
            assert_eq!(r.is_ok(), ok, "{r:?}");
            assert!(ok || matches!(r, Err(SyncError::Protocol(_))), "{r:?}");
        }
    }

    #[tokio::test]
    async fn eof_before_header_is_io_error() {
        let (a, mut b) = duplex(64);
        drop(a);
        assert!(matches!(read_msg(&mut b).await, Err(SyncError::Io(_))));
    }
}
