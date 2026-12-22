//! Gerätschlüssel und TLS 1.3 mit festgenagelten Schlüsseln. Alle Verbindungen über 127.0.0.1.

use std::io::{Read, Write};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::ResolvesClientCert;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::sign::CertifiedKey;
use rustls::{DigitallySignedStruct, SignatureScheme};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::{TlsAcceptor, TlsConnector};
use weile_sync::tls::{client_config, peer_fingerprint, server_config, PeerCheck};
use weile_sync::{fingerprint_of, Identity};

fn pin(fps: &[&str]) -> PeerCheck {
    let set: Vec<String> = fps.iter().map(|s| s.to_string()).collect();
    PeerCheck::Pinned(Arc::new(move |fp: &str| set.iter().any(|f| f == fp)))
}

fn name() -> ServerName<'static> {
    ServerName::try_from("weile-sync").unwrap()
}

async fn listen() -> (TcpListener, SocketAddr) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let a = l.local_addr().unwrap();
    (l, a)
}

/// Fehlerart hinter einem io::Error von tokio-rustls.
fn tls_error(e: &std::io::Error) -> Option<&rustls::Error> {
    e.get_ref().and_then(|i| i.downcast_ref::<rustls::Error>())
}

#[test]
fn identity_roundtrip_keeps_fingerprint() {
    let a = Identity::generate().unwrap();
    let fp = a.fingerprint();
    assert_eq!(fp.len(), 64);
    assert!(fp
        .chars()
        .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)));

    let again = Identity::from_pkcs8(&a.to_pkcs8()).unwrap();
    assert_eq!(again.fingerprint(), fp);
    assert_eq!(again.to_pkcs8(), a.to_pkcs8());
    // Neu ausgestelltes Zertifikat, derselbe Schlüssel: Fingerabdruck hängt nur am Schlüssel.
    assert_eq!(fingerprint_of(again.certificate_der()).unwrap(), fp);
    assert_eq!(fingerprint_of(a.certificate_der()).unwrap(), fp);

    let b = Identity::generate().unwrap();
    assert_ne!(b.fingerprint(), fp);

    assert!(Identity::from_pkcs8(b"kein schluessel").is_err());
    assert!(fingerprint_of(b"kein zertifikat").is_err());
}

/// Bekannte Antwort: Der Fingerabdruck ist SHA-256 über den SubjectPublicKeyInfo (nicht über das
/// ganze Zertifikat), klein hexadezimal. Zertifikat und Erwartung stammen von OpenSSL
/// (`openssl x509 -pubkey | openssl pkey -pubin -outform DER | sha256sum`).
#[test]
fn fingerprint_known_answer() {
    use base64::Engine as _;
    const CERT: &str = "MIIBgDCCASWgAwIBAgIUFtHWPcDiA2K+KnuhbGTdiTKFU78wCgYIKoZIzj0EAwIwFDES\
        MBAGA1UEAwwJd2VpbGUta2F0MCAXDTI2MTIyMTIxMzU1MloYDzIxMjYxMTI3MjEzNTUyWjAUMRIwEAYDVQQDDAl3\
        ZWlsZS1rYXQwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAATjGcjRcoKPGvaWEHYIXUbLtPEBtm7vfd9M5ncFcMXY\
        FR9jAWkDhBHfZah/yrKWTspjWTay1/FcsAS6ylllmEWKo1MwUTAdBgNVHQ4EFgQUBvKIHZ5UOTijZrWBybJG1GlC\
        BsowHwYDVR0jBBgwFoAUBvKIHZ5UOTijZrWBybJG1GlCBsowDwYDVR0TAQH/BAUwAwEB/zAKBggqhkjOPQQDAgNJ\
        ADBGAiEA8BTqiCZElnT7veb4KVvVcow0mwo0qLBmqS++GQjgTJMCIQCXU13tLZKt2vIO6ifGqGsHfVYZSLaBNSXG\
        yyKeDaYIwQ==";
    let der = base64::engine::general_purpose::STANDARD
        .decode(CERT.split_whitespace().collect::<String>())
        .unwrap();
    assert_eq!(
        fingerprint_of(&der).unwrap(),
        "ae8c54947d82c770ac5ee0add0e63d194fb2040712d60ecf63a08adcf48cf35e"
    );
}

#[tokio::test]
async fn pinned_peers_connect() {
    let a = Identity::generate().unwrap();
    let b = Identity::generate().unwrap();
    let (l, addr) = listen().await;

    let scfg = server_config(&a, pin(&[&b.fingerprint()]));
    let server = tokio::spawn(async move {
        let (tcp, _) = l.accept().await.unwrap();
        let mut s = TlsAcceptor::from(scfg).accept(tcp).await.unwrap();
        let (_, conn) = s.get_ref();
        assert_eq!(
            conn.protocol_version(),
            Some(rustls::ProtocolVersion::TLSv1_3)
        );
        let fp = peer_fingerprint(conn).unwrap();
        let mut buf = [0u8; 4];
        s.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"ping");
        s.write_all(b"pong").await.unwrap();
        s.flush().await.unwrap();
        fp
    });

    let ccfg = client_config(&b, pin(&[&a.fingerprint()]));
    let tcp = TcpStream::connect(addr).await.unwrap();
    let mut c = TlsConnector::from(ccfg).connect(name(), tcp).await.unwrap();
    let client_sees = peer_fingerprint(c.get_ref().1).unwrap();
    c.write_all(b"ping").await.unwrap();
    c.flush().await.unwrap();
    let mut buf = [0u8; 4];
    c.read_exact(&mut buf).await.unwrap();
    assert_eq!(&buf, b"pong");

    assert_eq!(client_sees, a.fingerprint());
    assert_eq!(server.await.unwrap(), b.fingerprint());
}

/// Der Server läuft hier ohne tokio-rustls direkt auf `rustls::ServerConnection`, damit der Test
/// sieht, wie viele Klartext-Bytes beim Server ankommen: keines. Der Client schickt nach seinem
/// Handshake sofort Anwendungsdaten; der Server schickt seine Ablehnung erst, nachdem sie
/// geschrieben sind, damit sie wirklich auf der Leitung lagen.
#[tokio::test]
async fn unknown_client_rejected_before_data() {
    let server_id = Identity::generate().unwrap();
    let x = Identity::generate().unwrap();
    let y = Identity::generate().unwrap();

    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let scfg = server_config(&server_id, pin(&[&x.fingerprint()]));
    let (written_tx, written_rx) = std::sync::mpsc::channel::<()>();
    let server = std::thread::spawn(move || {
        let (mut sock, _) = l.accept().unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut conn = rustls::ServerConnection::new(scfg).unwrap();
        let mut plaintext = Vec::new();
        let err = loop {
            while conn.wants_write() {
                conn.write_tls(&mut sock).unwrap();
            }
            if conn.read_tls(&mut sock).unwrap() == 0 {
                panic!("Client hat aufgelegt, bevor der Server abgelehnt hat");
            }
            match conn.process_new_packets() {
                Ok(_) => {
                    let mut buf = [0u8; 256];
                    while let Ok(n) = conn.reader().read(&mut buf) {
                        if n == 0 {
                            break;
                        }
                        plaintext.extend_from_slice(&buf[..n]);
                    }
                }
                Err(e) => break e,
            }
        };
        // Erst ablehnen, wenn der Client seine Daten abgeschickt hat.
        written_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        // Auch jetzt kommt nichts durch.
        let mut buf = [0u8; 256];
        if let Ok(n) = conn.reader().read(&mut buf) {
            plaintext.extend_from_slice(&buf[..n]);
        }
        let _ = conn.write_tls(&mut sock);
        let _ = sock.flush();
        (err, plaintext, conn.is_handshaking())
    });

    let ccfg = client_config(&y, pin(&[&server_id.fingerprint()]));
    let tcp = TcpStream::connect(addr).await.unwrap();
    // TLS 1.3: Aus Sicht des Clients steht der Handshake, bevor der Server sein Zertifikat prüft.
    let mut c = TlsConnector::from(ccfg).connect(name(), tcp).await.unwrap();
    c.write_all(b"geheime Sync-Nachricht").await.unwrap();
    c.flush().await.unwrap();
    written_tx.send(()).unwrap();
    let mut buf = Vec::new();
    let read = c.read_to_end(&mut buf).await;
    assert!(
        read.is_err() || buf.is_empty(),
        "Client bekam Daten: {buf:?}"
    );

    let (err, plaintext, still_handshaking) = tokio::task::spawn_blocking(move || server.join())
        .await
        .unwrap()
        .unwrap();
    assert!(
        matches!(err, rustls::Error::InvalidCertificate(_)),
        "falscher Fehler: {err:?}"
    );
    assert!(plaintext.is_empty(), "Server las Anwendungsdaten");
    assert!(still_handshaking);
}

#[tokio::test]
async fn unknown_server_rejected() {
    let x = Identity::generate().unwrap();
    let server_id = Identity::generate().unwrap();
    let client_id = Identity::generate().unwrap();
    let (l, addr) = listen().await;

    let scfg = server_config(&server_id, pin(&[&client_id.fingerprint()]));
    let server = tokio::spawn(async move {
        let (tcp, _) = l.accept().await.unwrap();
        TlsAcceptor::from(scfg).accept(tcp).await.map(|_| ())
    });

    let ccfg = client_config(&client_id, pin(&[&x.fingerprint()]));
    let tcp = TcpStream::connect(addr).await.unwrap();
    let err = TlsConnector::from(ccfg)
        .connect(name(), tcp)
        .await
        .map(|_| ())
        .unwrap_err();
    assert!(
        matches!(tls_error(&err), Some(rustls::Error::InvalidCertificate(_))),
        "falscher Fehler: {err:?}"
    );
    assert!(server.await.unwrap().is_err());
}

#[tokio::test]
async fn tls12_refused() {
    let server_id = Identity::generate().unwrap();
    let client_id = Identity::generate().unwrap();
    let (l, addr) = listen().await;

    let scfg = server_config(&server_id, pin(&[&client_id.fingerprint()]));
    let server = tokio::spawn(async move {
        let (tcp, _) = l.accept().await.unwrap();
        TlsAcceptor::from(scfg).accept(tcp).await.map(|_| ())
    });

    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let ccfg = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS12])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AcceptAny(provider)))
        .with_client_cert_resolver(Arc::new(Fixed(certified(&client_id, &client_id))));
    let tcp = TcpStream::connect(addr).await.unwrap();
    let err = TlsConnector::from(Arc::new(ccfg))
        .connect(name(), tcp)
        .await
        .map(|_| ())
        .unwrap_err();
    assert!(tls_error(&err).is_some(), "falscher Fehler: {err:?}");

    let server_err = server.await.unwrap().unwrap_err();
    assert!(
        matches!(
            tls_error(&server_err),
            Some(rustls::Error::PeerIncompatible(_))
        ),
        "falscher Fehler: {server_err:?}"
    );
}

/// Wer nur das Zertifikat eines festgenagelten Geräts hat (es ist öffentlich), aber nicht dessen
/// Schlüssel, kommt nicht hinein: Die Handshake-Signatur passt nicht zum Zertifikat.
#[tokio::test]
async fn copied_certificate_without_key_rejected() {
    let server_id = Identity::generate().unwrap();
    let victim = Identity::generate().unwrap();
    let attacker = Identity::generate().unwrap();
    let (l, addr) = listen().await;

    let scfg = server_config(&server_id, pin(&[&victim.fingerprint()]));
    let server = tokio::spawn(async move {
        let (tcp, _) = l.accept().await.unwrap();
        TlsAcceptor::from(scfg).accept(tcp).await.map(|_| ())
    });

    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let ccfg = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AcceptAny(provider)))
        .with_client_cert_resolver(Arc::new(Fixed(certified(&victim, &attacker))));
    let tcp = TcpStream::connect(addr).await.unwrap();
    if let Ok(mut c) = TlsConnector::from(Arc::new(ccfg))
        .connect(name(), tcp)
        .await
    {
        let _ = c.write_all(b"x").await;
        let _ = c.flush().await;
    }
    let err = server.await.unwrap().unwrap_err();
    assert!(
        matches!(tls_error(&err), Some(rustls::Error::InvalidCertificate(_))),
        "falscher Fehler: {err:?}"
    );
}

/// Kein Wiederaufnehmen von Sitzungen: Jede Verbindung fragt die Liste der Gegenstellen neu.
/// Ein entferntes Gerät kommt beim nächsten Verbinden nicht mehr hinein.
#[tokio::test]
async fn removed_peer_rejected_on_reconnect() {
    let a = Identity::generate().unwrap();
    let b = Identity::generate().unwrap();
    let (l, addr) = listen().await;

    let allowed = Arc::new(AtomicBool::new(true));
    let asked = Arc::new(AtomicUsize::new(0));
    let (allowed2, asked2, bfp) = (allowed.clone(), asked.clone(), b.fingerprint());
    let check = PeerCheck::Pinned(Arc::new(move |fp: &str| {
        asked2.fetch_add(1, Ordering::SeqCst);
        allowed2.load(Ordering::SeqCst) && fp == bfp
    }));
    let scfg = server_config(&a, check);
    let server = tokio::spawn(async move {
        let mut results = Vec::new();
        for _ in 0..3 {
            let (tcp, _) = l.accept().await.unwrap();
            match TlsAcceptor::from(scfg.clone()).accept(tcp).await {
                Ok(mut s) => {
                    let mut buf = [0u8; 1];
                    s.read_exact(&mut buf).await.unwrap();
                    s.write_all(b"k").await.unwrap();
                    s.flush().await.unwrap();
                    // Auf das Schließen des Clients warten, damit Tickets o. Ä. ankämen.
                    let _ = s.read(&mut buf).await;
                    results.push(true);
                }
                Err(_) => results.push(false),
            }
        }
        results
    });

    let ccfg = client_config(&b, pin(&[&a.fingerprint()]));
    for round in 0..3 {
        if round == 2 {
            allowed.store(false, Ordering::SeqCst);
        }
        let tcp = TcpStream::connect(addr).await.unwrap();
        if let Ok(mut c) = TlsConnector::from(ccfg.clone()).connect(name(), tcp).await {
            let _ = c.write_all(b"p").await;
            let _ = c.flush().await;
            let mut buf = [0u8; 1];
            let _ = c.read(&mut buf).await;
            let _ = c.shutdown().await;
        }
    }
    assert_eq!(server.await.unwrap(), vec![true, true, false]);
    assert_eq!(asked.load(Ordering::SeqCst), 3);
}

/// Beim Koppeln kennt keine Seite die andere: Jeder gültig signierte Schlüssel kommt durch, und
/// beide lesen den Fingerabdruck der Gegenstelle aus der Verbindung.
#[tokio::test]
async fn pairing_accepts_unknown_and_reports_fingerprint() {
    let a = Identity::generate().unwrap();
    let b = Identity::generate().unwrap();
    let (l, addr) = listen().await;

    let scfg = server_config(&a, PeerCheck::Pairing);
    let server = tokio::spawn(async move {
        let (tcp, _) = l.accept().await.unwrap();
        let mut s = TlsAcceptor::from(scfg).accept(tcp).await.unwrap();
        let fp = peer_fingerprint(s.get_ref().1).unwrap();
        let mut buf = [0u8; 1];
        s.read_exact(&mut buf).await.unwrap();
        fp
    });

    let ccfg = client_config(&b, PeerCheck::Pairing);
    let tcp = TcpStream::connect(addr).await.unwrap();
    let mut c = TlsConnector::from(ccfg).connect(name(), tcp).await.unwrap();
    assert_eq!(peer_fingerprint(c.get_ref().1).unwrap(), a.fingerprint());
    c.write_all(b"x").await.unwrap();
    c.flush().await.unwrap();
    assert_eq!(server.await.unwrap(), b.fingerprint());
}

/// Auch beim Koppeln Pflicht: Ein Client ohne Zertifikat kommt nicht durch.
#[tokio::test]
async fn pairing_requires_client_certificate() {
    let a = Identity::generate().unwrap();
    let (l, addr) = listen().await;
    let scfg = server_config(&a, PeerCheck::Pairing);
    let server = tokio::spawn(async move {
        let (tcp, _) = l.accept().await.unwrap();
        TlsAcceptor::from(scfg).accept(tcp).await.map(|_| ())
    });

    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let ccfg = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AcceptAny(provider)))
        .with_no_client_auth();
    let tcp = TcpStream::connect(addr).await.unwrap();
    if let Ok(mut c) = TlsConnector::from(Arc::new(ccfg))
        .connect(name(), tcp)
        .await
    {
        let _ = c.write_all(b"x").await;
        let _ = c.flush().await;
    }
    let err = server.await.unwrap().unwrap_err();
    assert!(
        matches!(
            tls_error(&err),
            Some(rustls::Error::NoCertificatesPresented)
        ),
        "falscher Fehler: {err:?}"
    );
}

// --- Hilfen für Clients, die sich nicht an die Regeln halten ---

/// Zertifikat von `cert`, signiert wird aber mit dem Schlüssel von `key`.
fn certified(cert: &Identity, key: &Identity) -> Arc<CertifiedKey> {
    let provider = rustls::crypto::aws_lc_rs::default_provider();
    let key = provider
        .key_provider
        .load_private_key(PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
            key.to_pkcs8(),
        )))
        .unwrap();
    Arc::new(CertifiedKey::new(
        vec![CertificateDer::from(cert.certificate_der().to_vec())],
        key,
    ))
}

#[derive(Debug)]
struct Fixed(Arc<CertifiedKey>);

impl ResolvesClientCert for Fixed {
    fn resolve(&self, _: &[&[u8]], _: &[SignatureScheme]) -> Option<Arc<CertifiedKey>> {
        Some(self.0.clone())
    }
    fn has_certs(&self) -> bool {
        true
    }
}

#[derive(Debug)]
struct AcceptAny(Arc<rustls::crypto::CryptoProvider>);

impl ServerCertVerifier for AcceptAny {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}
