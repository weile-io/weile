//! TLS 1.3 zwischen Weile-Geräten, beide Seiten mit festgenagelten, selbst signierten Schlüsseln.
//!
//! Die beiden Prüfer hier sind die einzige Authentisierung zwischen Geräten. Sie prüfen:
//! 1. die Handshake-Signatur (CertificateVerify) mit dem Schlüssel aus dem vorgezeigten
//!    Zertifikat, also dass die Gegenstelle den privaten Schlüssel besitzt;
//! 2. den Fingerabdruck dieses Schlüssels gegen die Liste der gekoppelten Geräte (`Pinned`),
//!    beim Koppeln (`Pairing`) gegen nichts.
//!
//! Name, Aussteller und Gültigkeitsdauer des Zertifikats werden bewusst nicht geprüft: Das
//! Zertifikat ist nur die Hülle des Schlüssels. Nur TLS 1.3, Client-Zertifikat immer Pflicht,
//! kein Wiederaufnehmen von Sitzungen (sonst entfiele die Prüfung beim erneuten Verbinden).
//!
//! rustls ruft erst `verify_*_cert` (Fingerabdruck), dann `verify_tls13_signature`; der
//! Handshake steht nur, wenn beides gelingt. Auf dem Server liefert `TlsAcceptor::accept` vorher
//! keinen Strom, aus dem Anwendungsdaten gelesen werden könnten.

use std::fmt;
use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{aws_lc_rs, CryptoProvider};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{
    CertificateError, CommonState, DigitallySignedStruct, DistinguishedName, SignatureScheme,
};
use weile_core::tr;

use crate::identity::fingerprint_of;
use crate::{Identity, Result, SyncError};

/// Welche Gegenstellen angenommen werden.
pub enum PeerCheck {
    /// Nur Fingerabdrücke, für die die Funktion `true` liefert (gekoppelte Geräte). Sie wird bei
    /// jedem Handshake neu gefragt.
    Pinned(Arc<dyn Fn(&str) -> bool + Send + Sync>),
    /// Kopplung: Jeder Schlüssel, der den Handshake gültig signiert. Den Fingerabdruck liest man
    /// danach mit [`peer_fingerprint`] aus der Verbindung.
    Pairing,
}

pub fn server_config(id: &Identity, check: PeerCheck) -> Arc<rustls::ServerConfig> {
    let provider = provider();
    let verifier = Arc::new(PeerVerifier::new(provider.clone(), check));
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .expect("aws-lc-rs kann TLS 1.3")
        .with_client_cert_verifier(verifier)
        .with_single_cert(vec![id.certificate()], id.private_key())
        .expect("Schlüssel beim Anlegen der Identität geprüft");
    config.session_storage = Arc::new(rustls::server::NoServerSessionStorage {});
    config.send_tls13_tickets = 0;
    Arc::new(config)
}

pub fn client_config(id: &Identity, check: PeerCheck) -> Arc<rustls::ClientConfig> {
    let provider = provider();
    let verifier = Arc::new(PeerVerifier::new(provider.clone(), check));
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .expect("aws-lc-rs kann TLS 1.3")
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_client_auth_cert(vec![id.certificate()], id.private_key())
        .expect("Schlüssel beim Anlegen der Identität geprüft");
    config.resumption = rustls::client::Resumption::disabled();
    config.enable_early_data = false;
    Arc::new(config)
}

/// Fingerabdruck der Gegenstelle einer fertigen Verbindung (Server- wie Client-Seite).
pub fn peer_fingerprint(conn: &CommonState) -> Result<String> {
    let cert = conn
        .peer_certificates()
        .and_then(|c| c.first())
        .ok_or_else(|| {
            SyncError::Rejected(tr!(
                "Gegenstelle hat kein Zertifikat vorgezeigt",
                "Peer presented no certificate"
            ))
        })?;
    fingerprint_of(cert)
}

fn provider() -> Arc<CryptoProvider> {
    Arc::new(aws_lc_rs::default_provider())
}

/// Ein Prüfer für beide Richtungen.
struct PeerVerifier {
    provider: Arc<CryptoProvider>,
    check: PeerCheck,
}

impl fmt::Debug for PeerVerifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mode = match self.check {
            PeerCheck::Pinned(_) => "Pinned",
            PeerCheck::Pairing => "Pairing",
        };
        f.debug_struct("PeerVerifier")
            .field("check", &mode)
            .finish()
    }
}

impl PeerVerifier {
    fn new(provider: Arc<CryptoProvider>, check: PeerCheck) -> Self {
        PeerVerifier { provider, check }
    }

    /// Fingerabdruck gegen die Liste. Zwischenzertifikate gibt es bei uns nicht.
    fn check_peer(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
    ) -> std::result::Result<(), rustls::Error> {
        if !intermediates.is_empty() {
            return Err(rustls::Error::InvalidCertificate(
                CertificateError::ApplicationVerificationFailure,
            ));
        }
        let fp = fingerprint_of(end_entity)
            .map_err(|_| rustls::Error::InvalidCertificate(CertificateError::BadEncoding))?;
        match &self.check {
            PeerCheck::Pairing => Ok(()),
            PeerCheck::Pinned(known) if known(&fp) => Ok(()),
            PeerCheck::Pinned(_) => Err(rustls::Error::InvalidCertificate(
                CertificateError::ApplicationVerificationFailure,
            )),
        }
    }

    fn tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// TLS 1.2 ist ohnehin abgeschaltet; falls doch einmal eine 1.2-Signatur ankommt: abweisen.
fn no_tls12() -> rustls::Error {
    rustls::Error::General("TLS 1.2 ist abgeschaltet".into())
}

impl ServerCertVerifier for PeerVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        self.check_peer(end_entity, intermediates)?;
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        Err(no_tls12())
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.schemes()
    }
}

impl ClientCertVerifier for PeerVerifier {
    fn offer_client_auth(&self) -> bool {
        true
    }

    fn client_auth_mandatory(&self) -> bool {
        true
    }

    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> std::result::Result<ClientCertVerified, rustls::Error> {
        self.check_peer(end_entity, intermediates)?;
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        Err(no_tls12())
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        self.tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.schemes()
    }
}
