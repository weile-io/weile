//! Rahmen: 4 Byte Länge (Big Endian) + JSON (UTF-8), höchstens 16 MiB.
//!
//! Fehlerverhalten von `read_msg`: Länge über der Grenze → `Protocol` (der Rumpf wird nicht
//! gelesen, der Aufrufer schließt die Verbindung); kein gültiges JSON/keine bekannte Nachricht →
//! `Protocol`; Ende des Datenstroms vor oder im Rahmen → `Io` (`UnexpectedEof`).

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use weile_core::tr;

use crate::msg::Msg;
use crate::{Result, SyncError};

pub(crate) const MAX_FRAME: usize = 16 * 1024 * 1024;

pub(crate) async fn write_msg<W: AsyncWrite + Unpin>(w: &mut W, m: &Msg) -> Result<()> {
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
    w.write_all(&(body.len() as u32).to_be_bytes()).await?;
    w.write_all(&body).await?;
    w.flush().await?;
    Ok(())
}

pub(crate) async fn read_msg<R: AsyncRead + Unpin>(r: &mut R) -> Result<Msg> {
    let mut header = [0u8; 4];
    r.read_exact(&mut header).await?;
    let len = u32::from_be_bytes(header) as usize;
    if len > MAX_FRAME {
        return Err(SyncError::Protocol(tr!(
            "Rahmen zu groß ({len} Byte)",
            "Frame too large ({len} bytes)"
        )));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body).await?;
    serde_json::from_slice(&body)
        .map_err(|e| SyncError::Protocol(tr!("Ungültige Nachricht: {e}", "Invalid message: {e}")))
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
            Msg::DigestReq { bucket: Some(7) },
            Msg::AttReq {
                hash: "ab".into(),
                offset: 3,
            },
            Msg::Error {
                code: "x".into(),
                message: "ä€".into(),
            },
        ];
        for m in &msgs {
            write_msg(&mut a, m).await.unwrap();
        }
        for m in &msgs {
            assert_eq!(&read_msg(&mut b).await.unwrap(), m);
        }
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

    #[tokio::test]
    async fn eof_before_header_is_io_error() {
        let (a, mut b) = duplex(64);
        drop(a);
        assert!(matches!(read_msg(&mut b).await, Err(SyncError::Io(_))));
    }
}
