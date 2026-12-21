//! Schlüssel dieses Geräts für den Abgleich.
//!
//! Ein Ed25519-Schlüssel mit selbst signiertem Zertifikat (Common Name `weile-sync`). Gegenstellen
//! erkennen das Gerät allein am Fingerabdruck: SHA-256 über das DER von SubjectPublicKeyInfo,
//! hex klein, 64 Zeichen (Modell Syncthing). Name und Gültigkeitsdauer des Zertifikats spielen
//! keine Rolle; deshalb wird es bei jedem Laden neu ausgestellt und nur der Schlüssel gespeichert.
//! Die Gerätekennung `deviceId` aus `device.json` ist davon getrennt.
//!
//! **Neu koppeln.** Ein im Verbund entfernter Schlüssel bleibt entfernt (`Store::peer_removed`,
//! `Running::removed_here`). Zurück kommt das Gerät nur mit einem neuen Schlüssel: Die App ruft
//! [`Identity::generate`] auf, speichert ihn, startet den Knoten neu und koppelt wie ein neues
//! Gerät; die Gerätekennung bleibt. Ein Gerät, das von der Entfernung noch nichts weiß, hat die
//! Kennung noch mit dem alten Schlüssel gekoppelt und weist die Kopplung mit „schon gekoppelt
//! (anderer Schlüssel), bitte zuerst entfernen“ ab (Oberfläche: Etappe 3b).

use std::fmt;
use std::fmt::Write as _;

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use sha2::{Digest, Sha256};
use weile_core::tr;

use crate::{Result, SyncError};

pub struct Identity {
    pkcs8: Vec<u8>,
    cert: CertificateDer<'static>,
    fingerprint: String,
}

impl Identity {
    /// Neuen Gerätschlüssel erzeugen.
    pub fn generate() -> Result<Identity> {
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ED25519).map_err(key_error)?;
        Self::build(key.serialize_der(), &key)
    }

    /// Gespeicherten Schlüssel (PKCS#8, DER) laden.
    pub fn from_pkcs8(der: &[u8]) -> Result<Identity> {
        let key = rcgen::KeyPair::try_from(der).map_err(key_error)?;
        if key.algorithm() != &rcgen::PKCS_ED25519 {
            return Err(SyncError::rejected(tr!(
                "Gerätschlüssel ist kein Ed25519-Schlüssel",
                "Device key is not an Ed25519 key"
            )));
        }
        Self::build(der.to_vec(), &key)
    }

    fn build(pkcs8: Vec<u8>, key: &rcgen::KeyPair) -> Result<Identity> {
        // Der TLS-Provider muss den Schlüssel laden können; dann können `tls::server_config` und
        // `tls::client_config` nicht mehr daran scheitern.
        rustls::crypto::aws_lc_rs::default_provider()
            .key_provider
            .load_private_key(PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
                pkcs8.clone(),
            )))?;
        let mut params = rcgen::CertificateParams::default();
        let mut dn = rcgen::DistinguishedName::new();
        dn.push(rcgen::DnType::CommonName, "weile-sync");
        params.distinguished_name = dn;
        let cert = params.self_signed(key).map_err(key_error)?.der().clone();
        let fingerprint = fingerprint_of(&cert)?;
        Ok(Identity {
            pkcs8,
            cert,
            fingerprint,
        })
    }

    /// Schlüssel zum Speichern (PKCS#8, DER). Geheim.
    pub fn to_pkcs8(&self) -> Vec<u8> {
        self.pkcs8.clone()
    }

    pub fn fingerprint(&self) -> String {
        self.fingerprint.clone()
    }

    /// Selbst signiertes Zertifikat (DER), das dieses Gerät im Handshake vorzeigt.
    pub fn certificate_der(&self) -> &[u8] {
        &self.cert
    }

    pub(crate) fn certificate(&self) -> CertificateDer<'static> {
        self.cert.clone()
    }

    pub(crate) fn private_key(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.pkcs8.clone()))
    }
}

/// Ohne Schlüssel, damit er nie in Protokollen landet.
impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Identity")
            .field("fingerprint", &self.fingerprint)
            .finish_non_exhaustive()
    }
}

/// Fingerabdruck des Schlüssels in einem Zertifikat (DER): SHA-256 über SubjectPublicKeyInfo.
pub fn fingerprint_of(cert_der: &[u8]) -> Result<String> {
    let der = CertificateDer::from(cert_der);
    let cert = webpki::EndEntityCert::try_from(&der).map_err(|e| {
        SyncError::rejected(tr!(
            "Zertifikat nicht lesbar: {e:?}",
            "Certificate unreadable: {e:?}"
        ))
    })?;
    let digest = Sha256::digest(cert.subject_public_key_info().as_ref());
    let mut hex = String::with_capacity(64);
    for b in digest {
        let _ = write!(hex, "{b:02x}");
    }
    Ok(hex)
}

fn key_error(e: rcgen::Error) -> SyncError {
    SyncError::rejected(tr!(
        "Gerätschlüssel unbrauchbar: {e}",
        "Device key unusable: {e}"
    ))
}
