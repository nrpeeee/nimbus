//! Self-signed Ed25519 X.509 v3 certificates and pinned mutual-TLS verifiers
//! built purely on `ring`, `rustls`, and `x509-parser` (zero extra deps).

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{ClientConfig, DigitallySignedStruct, DistinguishedName, ServerConfig, SignatureScheme};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use x509_parser::prelude::*;

/// Persisted on-device TLS identity (never synced).
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredIdentity {
    cert_der_b64: String,
    key_pkcs8_der_b64: String,
}

#[derive(Clone)]
pub struct DeviceIdentity {
    pub cert_der: Vec<u8>,
    pub key_pkcs8_der: Vec<u8>,
    pub fingerprint: String,
}

impl DeviceIdentity {
    pub fn generate(common_name: &str) -> Result<Self, String> {
        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).map_err(|e| format!("Ed25519 keygen failed: {e}"))?;
        let key_pair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).map_err(|e| format!("Ed25519 parse failed: {e}"))?;
        let cert_der = build_self_signed_ed25519_cert(common_name, &key_pair)?;
        let fingerprint = cert_fingerprint(&cert_der);
        Ok(Self { cert_der, key_pkcs8_der: pkcs8.as_ref().to_vec(), fingerprint })
    }

    pub fn load_or_create(path: &std::path::Path, common_name: &str) -> Result<Self, String> {
        if let Ok(raw) = std::fs::read_to_string(path)
            && let Ok(stored) = serde_json::from_str::<StoredIdentity>(&raw)
            && let (Ok(cert_der), Ok(key_pkcs8_der)) = (STANDARD.decode(&stored.cert_der_b64), STANDARD.decode(&stored.key_pkcs8_der_b64))
            && Ed25519KeyPair::from_pkcs8(&key_pkcs8_der).is_ok()
            && parse_x509_certificate(&cert_der).is_ok()
        {
            let fingerprint = cert_fingerprint(&cert_der);
            return Ok(Self { cert_der, key_pkcs8_der, fingerprint });
        }
        let id = Self::generate(common_name)?;
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let stored = StoredIdentity {
            cert_der_b64: STANDARD.encode(&id.cert_der),
            key_pkcs8_der_b64: STANDARD.encode(&id.key_pkcs8_der),
        };
        if let Ok(json) = serde_json::to_string(&stored) {
            let _ = write_private_file(path, json.as_bytes());
        }
        Ok(id)
    }

    pub fn cert_chain(&self) -> Vec<CertificateDer<'static>> {
        vec![CertificateDer::from(self.cert_der.clone())]
    }

    pub fn private_key(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key_pkcs8_der.clone()))
    }
}

fn write_private_file(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?;
        f.write_all(bytes)
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, bytes)
    }
}

/// Lowercase hex SHA-256 fingerprint of a DER-encoded X.509 certificate.
pub fn cert_fingerprint(cert_der: &[u8]) -> String {
    let digest = Sha256::digest(cert_der);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Constant-time string comparison (for 6-digit pairing codes and fingerprints).
pub fn ct_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

// ───────────────────── Minimal DER X.509 v3 Ed25519 builder ─────────────────────

fn der_len(len: usize) -> Vec<u8> {
    if len < 0x80 {
        vec![len as u8]
    } else if len <= 0xff {
        vec![0x81, len as u8]
    } else if len <= 0xffff {
        vec![0x82, (len >> 8) as u8, len as u8]
    } else {
        vec![0x83, (len >> 16) as u8, (len >> 8) as u8, len as u8]
    }
}

fn der_tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(1 + 4 + body.len());
    out.push(tag);
    out.extend_from_slice(&der_len(body.len()));
    out.extend_from_slice(body);
    out
}

fn der_seq(items: &[Vec<u8>]) -> Vec<u8> {
    let body: Vec<u8> = items.iter().flat_map(|v| v.iter().copied()).collect();
    der_tlv(0x30, &body)
}

fn der_set(items: &[Vec<u8>]) -> Vec<u8> {
    let body: Vec<u8> = items.iter().flat_map(|v| v.iter().copied()).collect();
    der_tlv(0x31, &body)
}

fn der_bit_string(bytes: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(1 + bytes.len());
    body.push(0x00); // 0 unused bits
    body.extend_from_slice(bytes);
    der_tlv(0x03, &body)
}

fn der_int(bytes: &[u8]) -> Vec<u8> {
    if bytes.is_empty() {
        return der_tlv(0x02, &[0]);
    }
    if bytes[0] & 0x80 != 0 {
        let mut b = Vec::with_capacity(1 + bytes.len());
        b.push(0);
        b.extend_from_slice(bytes);
        der_tlv(0x02, &b)
    } else {
        der_tlv(0x02, bytes)
    }
}

fn der_ed25519_alg_id() -> Vec<u8> {
    // OID 1.3.101.112 (id-Ed25519) — RFC 8410 omits parameters.
    der_seq(&[der_tlv(0x06, &[0x2b, 0x65, 0x70])])
}

fn der_common_name(cn: &str) -> Vec<u8> {
    let safe: String = cn.chars().filter(|c| c.is_ascii() && !c.is_control()).take(64).collect();
    let cn_val = if safe.is_empty() { "Nimbus".to_owned() } else { safe };
    // OID 2.5.4.3 (commonName)
    let atv = der_seq(&[der_tlv(0x06, &[0x55, 0x04, 0x03]), der_tlv(0x0c, cn_val.as_bytes())]);
    der_seq(&[der_set(&[atv])])
}

fn build_self_signed_ed25519_cert(common_name: &str, key_pair: &Ed25519KeyPair) -> Result<Vec<u8>, String> {
    let mut serial = [0u8; 16];
    getrandom::getrandom(&mut serial).map_err(|e| format!("random serial failed: {e}"))?;
    serial[0] &= 0x7f; // keep positive
    if serial[0] == 0 {
        serial[0] = 1;
    }

    let version = der_tlv(0xa0, &der_int(&[0x02])); // v3
    let alg = der_ed25519_alg_id();
    let name = der_common_name(common_name);
    // Long validity window (2024..2099) so offline LAN devices with drifted clocks stay functional.
    // Identity is strictly bound by pinned SHA-256 fingerprint, never by CA or clock.
    let validity = der_seq(&[der_tlv(0x18, b"20240101000000Z"), der_tlv(0x18, b"20991231235959Z")]);
    let spki = der_seq(&[alg.clone(), der_bit_string(key_pair.public_key().as_ref())]);
    let tbs = der_seq(&[version, der_int(&serial), alg.clone(), name.clone(), validity, name, spki]);
    let sig = key_pair.sign(&tbs);
    Ok(der_seq(&[tbs, alg, der_bit_string(sig.as_ref())]))
}

// ───────────────────── Handshake signature verification ─────────────────────

fn verify_ed25519_handshake(message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
    if dss.scheme != SignatureScheme::ED25519 {
        return Err(rustls::Error::InvalidCertificate(rustls::CertificateError::BadSignature));
    }
    let (_, parsed) = parse_x509_certificate(cert.as_ref())
        .map_err(|_| rustls::Error::InvalidCertificate(rustls::CertificateError::BadEncoding))?;
    let pub_key_bytes = parsed.public_key().subject_public_key.data.as_ref();
    let pk = UnparsedPublicKey::new(&ring::signature::ED25519, pub_key_bytes);
    pk.verify(message, dss.signature())
        .map(|()| HandshakeSignatureValid::assertion())
        .map_err(|_| rustls::Error::InvalidCertificate(rustls::CertificateError::BadSignature))
}

// ───────────────────── Client verifier (connecting to peer) ─────────────────────

#[derive(Debug)]
struct PinnedServerVerifier {
    expected_fp: Option<String>,
    captured_fp: Arc<Mutex<Option<String>>>,
}

impl ServerCertVerifier for PinnedServerVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let fp = cert_fingerprint(end_entity.as_ref());
        if let Some(expected) = &self.expected_fp
            && !ct_eq(&fp, &expected.to_ascii_lowercase())
        {
            return Err(rustls::Error::InvalidCertificate(rustls::CertificateError::Other(rustls::OtherError(Arc::new(
                std::io::Error::new(std::io::ErrorKind::PermissionDenied, "peer certificate fingerprint mismatch"),
            )))));
        }
        *self.captured_fp.lock().unwrap_or_else(|e| e.into_inner()) = Some(fp);
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_ed25519_handshake(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_ed25519_handshake(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }
}

// ───────────────────── Server verifier (accepting peer) ─────────────────────

/// Accepts any valid Ed25519 client certificate during TLS handshake so the
/// application layer can either:
/// * validate a pinned fingerprint for `LanEnvelope::Command`, or
/// * validate the one-time 6-digit pairing code for `LanEnvelope::Pair`.
///
/// The client's possession of the Ed25519 private key matching its presented
/// certificate IS cryptographically verified by `verify_tls1{2,3}_signature`.
#[derive(Debug)]
struct Ed25519ClientVerifier {
    strict_pins: Option<HashSet<String>>,
}

impl ClientCertVerifier for Ed25519ClientVerifier {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn client_auth_mandatory(&self) -> bool {
        true
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        let (_, parsed) = parse_x509_certificate(end_entity.as_ref())
            .map_err(|_| rustls::Error::InvalidCertificate(rustls::CertificateError::BadEncoding))?;
        if parsed.public_key().subject_public_key.data.len() != 32 {
            return Err(rustls::Error::InvalidCertificate(rustls::CertificateError::BadEncoding));
        }
        if let Some(pins) = &self.strict_pins {
            let fp = cert_fingerprint(end_entity.as_ref());
            if !pins.contains(&fp) {
                return Err(rustls::Error::InvalidCertificate(rustls::CertificateError::UnknownIssuer));
            }
        }
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_ed25519_handshake(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_ed25519_handshake(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }
}

pub fn build_server_config(identity: &DeviceIdentity) -> Result<Arc<ServerConfig>, String> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_client_cert_verifier(Arc::new(Ed25519ClientVerifier { strict_pins: None }))
        .with_single_cert(identity.cert_chain(), identity.private_key())
        .map_err(|e| e.to_string())?;
    Ok(Arc::new(cfg))
}

#[cfg(test)]
pub fn build_strict_server_config(identity: &DeviceIdentity, allowed_fps: HashSet<String>) -> Result<Arc<ServerConfig>, String> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let normalized = allowed_fps.into_iter().map(|s| s.to_ascii_lowercase()).collect();
    let cfg = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_client_cert_verifier(Arc::new(Ed25519ClientVerifier { strict_pins: Some(normalized) }))
        .with_single_cert(identity.cert_chain(), identity.private_key())
        .map_err(|e| e.to_string())?;
    Ok(Arc::new(cfg))
}

pub type CapturedFingerprint = Arc<Mutex<Option<String>>>;

pub fn build_client_config(
    identity: &DeviceIdentity,
    expected_server_fp: Option<String>,
) -> Result<(Arc<ClientConfig>, CapturedFingerprint), String> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let captured = Arc::new(Mutex::new(None));
    let verifier = Arc::new(PinnedServerVerifier {
        expected_fp: expected_server_fp.map(|s| s.to_ascii_lowercase()),
        captured_fp: captured.clone(),
    });
    let cfg = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_client_auth_cert(identity.cert_chain(), identity.private_key())
        .map_err(|e| e.to_string())?;
    Ok((Arc::new(cfg), captured))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio_rustls::{TlsAcceptor, TlsConnector};

    #[test]
    fn self_signed_ed25519_cert_parses_cleanly() {
        let id = DeviceIdentity::generate("Living room TV").unwrap();
        assert_eq!(id.fingerprint.len(), 64);
        let (rem, cert) = parse_x509_certificate(&id.cert_der).unwrap();
        assert!(rem.is_empty());
        assert_eq!(cert.subject().iter_common_name().next().unwrap().as_str().unwrap(), "Living room TV");
        assert_eq!(cert.public_key().subject_public_key.data.len(), 32);
    }

    #[tokio::test]
    async fn mtls_handshake_accepts_pinned_and_rejects_wrong_fingerprint() {
        let server_id = DeviceIdentity::generate("Server TV").unwrap();
        let client_id = DeviceIdentity::generate("Client Phone").unwrap();
        let wrong_id = DeviceIdentity::generate("Attacker").unwrap();

        let allowed = HashSet::from([client_id.fingerprint.clone()]);
        let server_cfg = build_strict_server_config(&server_id, allowed).unwrap();
        let acceptor = TlsAcceptor::from(server_cfg);

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server_task = tokio::spawn(async move {
            // Connection 1: valid pinned client
            let (sock, _) = listener.accept().await.unwrap();
            let mut tls = acceptor.accept(sock).await.unwrap();
            let mut buf = [0u8; 4];
            tls.read_exact(&mut buf).await.unwrap();
            assert_eq!(&buf, b"ping");
            tls.write_all(b"pong").await.unwrap();
            let _ = tls.shutdown().await;

            // Connection 2: server expects wrong fingerprint error OR client rejects bad pin
            let (sock, _) = listener.accept().await.unwrap();
            let _ = acceptor.accept(sock).await;
        });

        let (client_cfg, captured) = build_client_config(&client_id, Some(server_id.fingerprint.clone())).unwrap();
        let connector = TlsConnector::from(client_cfg);
        let sock = TcpStream::connect(addr).await.unwrap();
        let mut tls = connector
            .connect(ServerName::IpAddress(rustls::pki_types::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST.into())), sock)
            .await
            .unwrap();
        assert_eq!(captured.lock().unwrap().as_deref(), Some(server_id.fingerprint.as_str()));
        tls.write_all(b"ping").await.unwrap();
        let mut buf = [0u8; 4];
        tls.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"pong");

        // Wrong expected server fingerprint MUST fail!
        let (bad_client_cfg, _) = build_client_config(&wrong_id, Some(wrong_id.fingerprint.clone())).unwrap();
        let bad_connector = TlsConnector::from(bad_client_cfg);
        let sock2 = TcpStream::connect(addr).await.unwrap();
        let res = bad_connector
            .connect(ServerName::IpAddress(rustls::pki_types::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST.into())), sock2)
            .await;
        assert!(res.is_err(), "mTLS must reject mismatched server fingerprint");

        server_task.await.unwrap();
    }
}
