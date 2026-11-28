use crate::casting::CastError;
use prost::Message;
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{
    self, UnparsedPublicKey, VerificationAlgorithm, RSA_PKCS1_1024_8192_SHA1_FOR_LEGACY_USE_ONLY,
    RSA_PKCS1_1024_8192_SHA256_FOR_LEGACY_USE_ONLY, RSA_PSS_2048_8192_SHA256,
};
use std::time::{SystemTime, UNIX_EPOCH};
use x509_parser::certificate::X509Certificate;
use x509_parser::oid_registry::{
    OID_PKCS1_RSASSAPSS, OID_PKCS1_SHA1WITHRSA, OID_PKCS1_SHA256WITHRSA, OID_PKCS1_SHA384WITHRSA,
    OID_PKCS1_SHA512WITHRSA,
};
use x509_parser::pem::parse_x509_pem;
use x509_parser::prelude::FromDer;

pub const NS_DEVICE_AUTH: &str = "urn:x-cast:com.google.cast.tp.deviceauth";

#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum SignatureAlgorithm {
    Unspecified = 0,
    RsassaPkcs1v15 = 1,
    RsassaPss = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, prost::Enumeration)]
#[repr(i32)]
pub enum HashAlgorithm {
    Sha1 = 0,
    Sha256 = 1,
}

#[derive(Clone, PartialEq, Message)]
pub struct AuthChallenge {
    #[prost(enumeration = "SignatureAlgorithm", optional, tag = "1")]
    pub signature_algorithm: Option<i32>,
    #[prost(bytes = "vec", optional, tag = "2")]
    pub sender_nonce: Option<Vec<u8>>,
    #[prost(enumeration = "HashAlgorithm", optional, tag = "3")]
    pub hash_algorithm: Option<i32>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AuthResponse {
    #[prost(bytes = "vec", required, tag = "1")]
    pub signature: Vec<u8>,
    #[prost(bytes = "vec", required, tag = "2")]
    pub client_auth_certificate: Vec<u8>,
    #[prost(bytes = "vec", repeated, tag = "3")]
    pub intermediate_certificate: Vec<Vec<u8>>,
    #[prost(enumeration = "SignatureAlgorithm", optional, tag = "4")]
    pub signature_algorithm: Option<i32>,
    #[prost(bytes = "vec", optional, tag = "5")]
    pub sender_nonce: Option<Vec<u8>>,
    #[prost(enumeration = "HashAlgorithm", optional, tag = "6")]
    pub hash_algorithm: Option<i32>,
    #[prost(bytes = "vec", optional, tag = "7")]
    pub crl: Option<Vec<u8>>,
}

#[derive(Clone, PartialEq, Message)]
pub struct AuthError {
    #[prost(int32, required, tag = "1")]
    pub error_type: i32,
}

#[derive(Clone, PartialEq, Message)]
pub struct SerialNumberRange {
    #[prost(bytes = "vec", optional, tag = "1")]
    pub issuer_public_key_hash: Option<Vec<u8>>,
    #[prost(uint64, optional, tag = "2")]
    pub first_serial_number: Option<u64>,
    #[prost(uint64, optional, tag = "3")]
    pub last_serial_number: Option<u64>,
}

#[derive(Clone, PartialEq, Message)]
pub struct TbsCrl {
    #[prost(uint64, optional, tag = "1")]
    pub version: Option<u64>,
    #[prost(uint64, optional, tag = "2")]
    pub not_before_seconds: Option<u64>,
    #[prost(uint64, optional, tag = "3")]
    pub not_after_seconds: Option<u64>,
    #[prost(bytes = "vec", repeated, tag = "4")]
    pub revoked_public_key_hashes: Vec<Vec<u8>>,
    #[prost(message, repeated, tag = "5")]
    pub revoked_serial_number_ranges: Vec<SerialNumberRange>,
}

#[derive(Clone, PartialEq, Message)]
pub struct CastCrl {
    #[prost(bytes = "vec", optional, tag = "1")]
    pub tbs_crl: Option<Vec<u8>>,
    #[prost(bytes = "vec", optional, tag = "2")]
    pub signature: Option<Vec<u8>>,
    #[prost(bytes = "vec", optional, tag = "3")]
    pub signer_cert: Option<Vec<u8>>,
}

#[derive(Clone, PartialEq, Message)]
pub struct DeviceAuthMessage {
    #[prost(message, optional, tag = "1")]
    pub challenge: Option<AuthChallenge>,
    #[prost(message, optional, tag = "2")]
    pub response: Option<AuthResponse>,
    #[prost(message, optional, tag = "3")]
    pub error: Option<AuthError>,
}

pub struct AuthTrustAnchors {
    /// DER-encoded Google Cast Root CA certificates (Google Cast Root CA + Eureka Gen1 Root CA)
    pub root_ca_ders: Vec<Vec<u8>>,
    /// Optional escape hatch for legacy Chromecasts with expired intermediate CAs (e.g. Chromecast 2)
    pub allow_expired_intermediates: bool,
}

impl AuthTrustAnchors {
    pub fn from_pem_bytes(mut pem_bytes: &[u8]) -> Result<Self, CastError> {
        let mut root_ca_ders = Vec::new();
        while !pem_bytes.is_empty() {
            match parse_x509_pem(pem_bytes) {
                Ok((rem, pem)) => {
                    pem_bytes = rem;
                    if pem.label == "CERTIFICATE" {
                        root_ca_ders.push(pem.contents);
                    }
                }
                Err(_) => break,
            }
        }
        if root_ca_ders.is_empty() {
            return Err(CastError::Auth(
                "No PEM certificates found in Cast Root CA bundle".into(),
            ));
        }
        Ok(Self {
            root_ca_ders,
            allow_expired_intermediates: false,
        })
    }
}

/// Builds a binary `DeviceAuthMessage` challenge with a 16-byte cryptographic nonce.
pub fn build_challenge() -> Result<(Vec<u8>, Vec<u8>), CastError> {
    let mut nonce = vec![0u8; 16];
    SystemRandom::new()
        .fill(&mut nonce)
        .map_err(|_| CastError::Auth("Failed to generate random auth nonce".into()))?;

    let msg = DeviceAuthMessage {
        challenge: Some(AuthChallenge {
            signature_algorithm: Some(SignatureAlgorithm::RsassaPkcs1v15 as i32),
            sender_nonce: Some(nonce.clone()),
            hash_algorithm: Some(HashAlgorithm::Sha256 as i32),
        }),
        response: None,
        error: None,
    };

    Ok((nonce, msg.encode_to_vec()))
}

/// Verifies the receiver's `DeviceAuthMessage` response against the TLS peer certificate
/// and the trusted Google Cast Root CA chain.
pub fn verify_auth_message(
    raw_protobuf: &[u8],
    expected_nonce: &[u8],
    peer_cert_der: &[u8],
    anchors: &AuthTrustAnchors,
) -> Result<(), CastError> {
    let auth_msg = DeviceAuthMessage::decode(raw_protobuf)
        .map_err(|e| CastError::Auth(format!("Invalid DeviceAuthMessage protobuf: {e}")))?;

    if let Some(err) = auth_msg.error {
        return Err(CastError::Auth(format!(
            "Chromecast returned AuthError (code {})",
            err.error_type
        )));
    }

    let response = auth_msg
        .response
        .ok_or_else(|| CastError::Auth("DeviceAuthMessage missing AuthResponse".into()))?;

    let now_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| CastError::Auth("System clock precedes UNIX epoch".into()))?
        .as_secs() as i64;

    // 1. The TLS certificate only has to parse: devices generate it themselves, often with a clock-less validity
    // window, so (like Chrome) its dates are not checked. What matters is that the device key signs it below.
    X509Certificate::from_der(peer_cert_der)
        .map_err(|e| CastError::Auth(format!("Invalid TLS peer certificate DER: {e}")))?;

    // 2. Verify nonce and construct signed payload (`nonce || peer_cert_der` when nonce is echoed)
    let signed_payload = match &response.sender_nonce {
        Some(echoed_nonce) => {
            if echoed_nonce.as_slice() != expected_nonce {
                return Err(CastError::Auth(
                    "AuthResponse sender_nonce mismatch (possible replay attack)".into(),
                ));
            }
            let mut buf = Vec::with_capacity(expected_nonce.len() + peer_cert_der.len());
            buf.extend_from_slice(expected_nonce);
            buf.extend_from_slice(peer_cert_der);
            buf
        }
        None => {
            // Legacy 1st-gen firmware without nonce echo signs raw peer_cert_der
            peer_cert_der.to_vec()
        }
    };

    // 3. Parse device leaf certificate and verify its signature over `signed_payload`
    let (_, device_cert) = X509Certificate::from_der(&response.client_auth_certificate)
        .map_err(|e| CastError::Auth(format!("Invalid client_auth_certificate DER: {e}")))?;
    check_validity(&device_cert, now_unix, "Device certificate")?;

    let sig_alg = response
        .signature_algorithm
        .unwrap_or(SignatureAlgorithm::RsassaPkcs1v15 as i32);
    let hash_alg = response
        .hash_algorithm
        .unwrap_or(HashAlgorithm::Sha1 as i32);

    let ring_alg: &'static dyn VerificationAlgorithm = match (sig_alg, hash_alg) {
        (1, 1) => &RSA_PKCS1_1024_8192_SHA256_FOR_LEGACY_USE_ONLY,
        (1, 0) => &RSA_PKCS1_1024_8192_SHA1_FOR_LEGACY_USE_ONLY,
        (2, 1) => &RSA_PSS_2048_8192_SHA256,
        _ => {
            return Err(CastError::Auth(format!(
                "Unsupported Cast signature/hash algorithm pair: sig={sig_alg}, hash={hash_alg}"
            )));
        }
    };

    let device_spki = rsa_key_bytes(&device_cert);
    UnparsedPublicKey::new(ring_alg, device_spki)
        .verify(&signed_payload, &response.signature)
        .map_err(|_| {
            CastError::Auth("Device certificate signature over TLS peer cert failed".into())
        })?;

    // 4. Verify certificate chain: device_cert -> intermediate_certificate[..] -> trusted Google Root CA
    verify_cert_chain(
        &device_cert,
        &response.intermediate_certificate,
        &anchors.root_ca_ders,
        now_unix,
        anchors.allow_expired_intermediates,
    )?;

    if let Some(crl_bytes) = &response.crl {
        if !crl_bytes.is_empty() {
            verify_crl(
                crl_bytes,
                &device_cert,
                &response.intermediate_certificate,
                anchors,
                now_unix,
            )?;
        }
    }
    Ok(())
}

fn verify_cert_chain(
    leaf: &X509Certificate<'_>,
    intermediate_ders: &[Vec<u8>],
    root_ders: &[Vec<u8>],
    now_unix: i64,
    allow_expired_intermediates: bool,
) -> Result<(), CastError> {
    let mut intermediates = Vec::with_capacity(intermediate_ders.len());
    for (idx, der) in intermediate_ders.iter().enumerate() {
        let (_, cert) = X509Certificate::from_der(der)
            .map_err(|e| CastError::Auth(format!("Invalid intermediate cert #{idx}: {e}")))?;
        if !cert.is_ca() {
            return Err(CastError::Auth(format!(
                "Intermediate cert #{idx} lacks CA BasicConstraints"
            )));
        }
        if !allow_expired_intermediates {
            check_validity(&cert, now_unix, &format!("Intermediate cert #{idx}"))?;
        }
        intermediates.push(cert);
    }

    let mut roots = Vec::with_capacity(root_ders.len());
    for (idx, der) in root_ders.iter().enumerate() {
        let (_, cert) = X509Certificate::from_der(der)
            .map_err(|e| CastError::Auth(format!("Invalid trusted Root CA #{idx}: {e}")))?;
        roots.push(cert);
    }

    // Walk up the chain by matching Issuer DN -> Subject DN and verifying X.509 signatures
    let mut current_tbs = leaf.tbs_certificate.as_ref();
    let mut current_sig = leaf.signature_value.as_ref();
    let mut current_sig_oid = leaf.signature_algorithm.algorithm.clone();
    let mut current_issuer = leaf.issuer();
    let mut visited_intermediates = vec![false; intermediates.len()];

    for _depth in 0..=intermediates.len() {
        // Check if a trusted Google Cast Root CA directly issued the current certificate
        for root in &roots {
            if root.subject() == current_issuer
                && verify_x509_sig(
                    current_tbs,
                    current_sig,
                    &current_sig_oid,
                    rsa_key_bytes(root),
                )
                .is_ok()
            {
                return Ok(());
            }
        }

        // Otherwise find the matching intermediate CA in the chain
        let next_idx = intermediates
            .iter()
            .enumerate()
            .find(|(i, c)| !visited_intermediates[*i] && c.subject() == current_issuer)
            .map(|(i, _)| i)
            .ok_or_else(|| {
                CastError::Auth(format!(
                    "Untrusted or incomplete Cast certificate chain (missing issuer: {current_issuer})"
                ))
            })?;

        let issuer_cert = &intermediates[next_idx];
        verify_x509_sig(
            current_tbs,
            current_sig,
            &current_sig_oid,
            rsa_key_bytes(issuer_cert),
        )?;

        visited_intermediates[next_idx] = true;
        current_tbs = issuer_cert.tbs_certificate.as_ref();
        current_sig = issuer_cert.signature_value.as_ref();
        current_sig_oid = issuer_cert.signature_algorithm.algorithm.clone();
        current_issuer = issuer_cert.issuer();
    }

    Err(CastError::Auth(
        "Certificate chain did not terminate at a trusted Google Cast Root CA".into(),
    ))
}

fn verify_x509_sig(
    tbs_der: &[u8],
    sig_bytes: &[u8],
    oid: &x509_parser::der_parser::oid::Oid<'_>,
    issuer_spki: &[u8],
) -> Result<(), CastError> {
    let alg: &'static dyn VerificationAlgorithm = if *oid == OID_PKCS1_SHA256WITHRSA {
        &signature::RSA_PKCS1_2048_8192_SHA256
    } else if *oid == OID_PKCS1_SHA384WITHRSA {
        &signature::RSA_PKCS1_2048_8192_SHA384
    } else if *oid == OID_PKCS1_SHA512WITHRSA {
        &signature::RSA_PKCS1_2048_8192_SHA512
    } else if *oid == OID_PKCS1_SHA1WITHRSA {
        &RSA_PKCS1_1024_8192_SHA1_FOR_LEGACY_USE_ONLY
    } else if *oid == OID_PKCS1_RSASSAPSS {
        &RSA_PSS_2048_8192_SHA256
    } else {
        return Err(CastError::Auth(format!(
            "Unsupported X.509 certificate signature OID: {oid}"
        )));
    };

    UnparsedPublicKey::new(alg, issuer_spki)
        .verify(tbs_der, sig_bytes)
        .map_err(|_| CastError::Auth("X.509 certificate signature verification failed".into()))
}

fn check_validity(cert: &X509Certificate<'_>, now_unix: i64, label: &str) -> Result<(), CastError> {
    let nb = cert.validity().not_before.timestamp();
    let na = cert.validity().not_after.timestamp();
    if now_unix < nb || now_unix > na {
        return Err(CastError::Auth(format!(
            "{label} is expired or not yet valid (now={now_unix}, valid={nb}..{na})"
        )));
    }
    Ok(())
}
fn verify_crl(
    crl_bytes: &[u8],
    leaf: &X509Certificate<'_>,
    intermediate_ders: &[Vec<u8>],
    anchors: &AuthTrustAnchors,
    now_unix: i64,
) -> Result<(), CastError> {
    let crl = CastCrl::decode(crl_bytes)
        .map_err(|e| CastError::Auth(format!("Invalid CastCRL protobuf: {e}")))?;

    let tbs_bytes = crl
        .tbs_crl
        .as_deref()
        .ok_or_else(|| CastError::Auth("CastCRL missing tbs_crl".into()))?;
    let sig_bytes = crl
        .signature
        .as_deref()
        .ok_or_else(|| CastError::Auth("CastCRL missing signature".into()))?;
    let signer_der = crl
        .signer_cert
        .as_deref()
        .ok_or_else(|| CastError::Auth("CastCRL missing signer_cert".into()))?;

    // 1. Validate the CRL signer certificate against the trusted Cast Root CAs
    let (_, signer_cert) = X509Certificate::from_der(signer_der)
        .map_err(|e| CastError::Auth(format!("Invalid CRL signer certificate DER: {e}")))?;
    check_validity(&signer_cert, now_unix, "Cast CRL signer certificate")?;
    verify_cert_chain(&signer_cert, &[], &anchors.root_ca_ders, now_unix, false)?;

    // 2. Verify RSASSA-PKCS1-v1.5 SHA-256 signature over tbs_crl
    UnparsedPublicKey::new(
        &signature::RSA_PKCS1_2048_8192_SHA256,
        rsa_key_bytes(&signer_cert),
    )
    .verify(tbs_bytes, sig_bytes)
    .map_err(|_| CastError::Auth("CastCRL signature verification failed".into()))?;

    // 3. Decode TbsCRL and verify its timestamp window
    let tbs = TbsCrl::decode(tbs_bytes)
        .map_err(|e| CastError::Auth(format!("Invalid TbsCRL protobuf: {e}")))?;

    let now_u64 = u64::try_from(now_unix).unwrap_or(0);
    if let (Some(nb), Some(na)) = (tbs.not_before_seconds, tbs.not_after_seconds) {
        if now_u64 < nb || now_u64 > na {
            return Err(CastError::Auth(format!(
                "CastCRL is expired or not yet valid (now={now_u64}, valid={nb}..{na})"
            )));
        }
    }

    // 4. Check leaf + intermediate certificates against revoked SPKI hashes and serial ranges
    let mut parsed_intermediates = Vec::with_capacity(intermediate_ders.len());
    for der in intermediate_ders {
        let (_, cert) = X509Certificate::from_der(der).map_err(|e| {
            CastError::Auth(format!("Invalid intermediate cert during CRL check: {e}"))
        })?;
        parsed_intermediates.push(cert);
    }

    let mut root_certs = Vec::with_capacity(anchors.root_ca_ders.len());
    for der in &anchors.root_ca_ders {
        let (_, root) = X509Certificate::from_der(der)
            .map_err(|e| CastError::Auth(format!("Invalid root cert during CRL check: {e}")))?;
        root_certs.push(root);
    }

    let chain_certs: Vec<&X509Certificate<'_>> = std::iter::once(leaf)
        .chain(parsed_intermediates.iter())
        .collect();

    for (idx, cert) in chain_certs.iter().enumerate() {
        // Check revoked SPKI SHA-256 hashes
        let spki_hash = ring::digest::digest(&ring::digest::SHA256, cert.public_key().raw);
        if tbs
            .revoked_public_key_hashes
            .iter()
            .any(|h| h.as_slice() == spki_hash.as_ref())
        {
            return Err(CastError::Auth(
                "Chromecast certificate public key is revoked by CastCRL".into(),
            ));
        }

        // Check issuer-scoped serial number ranges (issuer must appear later in chain or in roots)
        let issuer_spki = chain_certs[(idx + 1)..]
            .iter()
            .find(|c| c.subject() == cert.issuer())
            .map(|c| c.public_key().raw)
            .or_else(|| {
                root_certs
                    .iter()
                    .find(|r| r.subject() == cert.issuer())
                    .map(|r| r.public_key().raw)
            });

        if let (Some(issuer_spki), Some(serial)) = (issuer_spki, serial_to_u64(cert.raw_serial())) {
            let issuer_hash = ring::digest::digest(&ring::digest::SHA256, issuer_spki);
            for range in &tbs.revoked_serial_number_ranges {
                if range.issuer_public_key_hash.as_deref() == Some(issuer_hash.as_ref()) {
                    let first = range.first_serial_number.unwrap_or(u64::MAX);
                    let last = range.last_serial_number.unwrap_or(0);
                    if serial >= first && serial <= last {
                        return Err(CastError::Auth(format!(
                            "Chromecast certificate serial {serial} is revoked by CastCRL"
                        )));
                    }
                }
            }
        }
    }

    Ok(())
}

fn serial_to_u64(raw_be: &[u8]) -> Option<u64> {
    let trimmed = match raw_be.iter().position(|&b| b != 0) {
        Some(idx) => &raw_be[idx..],
        None => return Some(0),
    };
    if trimmed.len() > 8 {
        return None;
    }
    let mut buf = [0u8; 8];
    buf[(8 - trimmed.len())..].copy_from_slice(trimmed);
    Some(u64::from_be_bytes(buf))
}

/// The bare RSAPublicKey (PKCS#1) inside a certificate's SubjectPublicKeyInfo, which is what `ring` verifies against.
/// (`public_key().raw` is the whole SPKI wrapper and makes every RSA verification fail.)
fn rsa_key_bytes<'a>(cert: &'a X509Certificate<'_>) -> &'a [u8] {
    &cert.public_key().subject_public_key.data
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::{
        date_time_ymd, BasicConstraints, CertificateParams, DistinguishedName, DnType, IsCa,
        Issuer, KeyPair, KeyUsagePurpose, SerialNumber, PKCS_RSA_SHA256,
    };
    use ring::signature::RsaKeyPair;
    use rsa::pkcs8::EncodePrivateKey;
    use rsa::RsaPrivateKey;
    use rustls::pki_types::PrivatePkcs8KeyDer;

    struct TestRsaIdentity {
        rcgen_kp: KeyPair,
        ring_kp: RsaKeyPair,
    }

    impl TestRsaIdentity {
        fn generate() -> Self {
            let mut rng = rsa::rand_core::OsRng;
            let priv_key = RsaPrivateKey::new(&mut rng, 2048).expect("generate 2048-bit RSA key");
            let pkcs8 = priv_key.to_pkcs8_der().expect("encode PKCS#8 DER");
            let pkcs8_bytes = pkcs8.as_bytes();

            let rcgen_kp = KeyPair::from_pkcs8_der_and_sign_algo(
                &PrivatePkcs8KeyDer::from(pkcs8_bytes.to_vec()),
                &PKCS_RSA_SHA256,
            )
            .expect("load RSA key into rcgen");
            let ring_kp = RsaKeyPair::from_pkcs8(pkcs8_bytes).expect("load RSA key into ring");

            Self { rcgen_kp, ring_kp }
        }

        fn sign_sha256(&self, data: &[u8]) -> Vec<u8> {
            let mut sig = vec![0u8; self.ring_kp.public().modulus_len()];
            self.ring_kp
                .sign(
                    &ring::signature::RSA_PKCS1_SHA256,
                    &SystemRandom::new(),
                    data,
                    &mut sig,
                )
                .expect("sign payload");
            sig
        }
    }

    struct TestCastPki {
        root_der: Vec<u8>,
        root_id: TestRsaIdentity,
        root_params: CertificateParams,
        ica_der: Vec<u8>,
        leaf_der: Vec<u8>,
        leaf_id: TestRsaIdentity,
        peer_tls_der: Vec<u8>,
    }
    
    fn cn_dn(cn: &str) -> DistinguishedName {
        let mut dn = DistinguishedName::new();
        dn.push(DnType::CommonName, cn);
        dn
    }

    fn build_test_pki(expired_ica: bool, leaf_serial: u64) -> TestCastPki {
        let root_id = TestRsaIdentity::generate();
        let mut root_params = CertificateParams::new(vec!["Test Cast Root CA".to_string()]).unwrap();
        root_params.distinguished_name = cn_dn("Test Cast Root CA");
        root_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        root_params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let root_cert = root_params.self_signed(&root_id.rcgen_kp).unwrap();
        let root_issuer = Issuer::new(root_params.clone(), &root_id.rcgen_kp);

        let ica_id = TestRsaIdentity::generate();
        let mut ica_params = CertificateParams::new(vec!["Test Cast ICA".to_string()]).unwrap();
        ica_params.distinguished_name = cn_dn("Test Cast ICA");
        ica_params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        ica_params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        if expired_ica {
            ica_params.not_before = date_time_ymd(2020, 1, 1);
            ica_params.not_after = date_time_ymd(2025, 3, 9);
        }
        let ica_cert = ica_params.signed_by(&ica_id.rcgen_kp, &root_issuer).unwrap();
        let ica_issuer = Issuer::new(ica_params, &ica_id.rcgen_kp);

        let leaf_id = TestRsaIdentity::generate();
        let mut leaf_params =
            CertificateParams::new(vec!["Test Chromecast Leaf".to_string()]).unwrap();
        leaf_params.distinguished_name = cn_dn("Test Chromecast Leaf");
        leaf_params.serial_number = Some(SerialNumber::from(leaf_serial));
        let leaf_cert = leaf_params.signed_by(&leaf_id.rcgen_kp, &ica_issuer).unwrap();

        let peer_id = TestRsaIdentity::generate();
        let peer_params = CertificateParams::new(vec!["chromecast.local".to_string()]).unwrap();
        let peer_cert = peer_params.self_signed(&peer_id.rcgen_kp).unwrap();

        TestCastPki {
            root_der: root_cert.der().as_ref().to_vec(),
            root_id,
            root_params,
            ica_der: ica_cert.der().as_ref().to_vec(),
            leaf_der: leaf_cert.der().as_ref().to_vec(),
            leaf_id,
            peer_tls_der: peer_cert.der().as_ref().to_vec(),
        }
    }

    fn build_signed_auth_msg(
        pki: &TestCastPki,
        nonce: &[u8],
        crl_bytes: Option<Vec<u8>>,
    ) -> Vec<u8> {
        let mut signed_payload = Vec::with_capacity(nonce.len() + pki.peer_tls_der.len());
        signed_payload.extend_from_slice(nonce);
        signed_payload.extend_from_slice(&pki.peer_tls_der);

        let signature = pki.leaf_id.sign_sha256(&signed_payload);

        DeviceAuthMessage {
            challenge: None,
            response: Some(AuthResponse {
                signature,
                client_auth_certificate: pki.leaf_der.clone(),
                intermediate_certificate: vec![pki.ica_der.clone()],
                signature_algorithm: Some(SignatureAlgorithm::RsassaPkcs1v15 as i32),
                sender_nonce: Some(nonce.to_vec()),
                hash_algorithm: Some(HashAlgorithm::Sha256 as i32),
                crl: crl_bytes,
            }),
            error: None,
        }
        .encode_to_vec()
    }

    fn build_signed_crl(pki: &TestCastPki, tbs: TbsCrl) -> Vec<u8> {
        let crl_signer_id = TestRsaIdentity::generate();
        let mut signer_params =
            CertificateParams::new(vec!["Cast CRL Signer".to_string()]).unwrap();
        signer_params.not_before = date_time_ymd(2024, 1, 1);
        signer_params.not_after = date_time_ymd(2034, 1, 1);

        let root_issuer = Issuer::new(pki.root_params.clone(), &pki.root_id.rcgen_kp);
        let signer_cert = signer_params
            .signed_by(&crl_signer_id.rcgen_kp, &root_issuer)
            .unwrap();

        let tbs_bytes = tbs.encode_to_vec();
        let signature = crl_signer_id.sign_sha256(&tbs_bytes);

        CastCrl {
            tbs_crl: Some(tbs_bytes),
            signature: Some(signature),
            signer_cert: Some(signer_cert.der().as_ref().to_vec()),
        }
        .encode_to_vec()
    }

    #[test]
    fn embedded_google_root_cas_parse_both_certs() {
        let anchors = AuthTrustAnchors::from_pem_bytes(include_bytes!("../../certs/cast_root_cas.pem"))
            .expect("embedded cast_root_cas.pem must parse");
        assert_eq!(anchors.root_ca_ders.len(), 2);
    }

    #[test]
    fn valid_chain_and_challenge_succeeds() {
        let pki = build_test_pki(false, 100);
        let (nonce, _) = build_challenge().unwrap();
        let msg = build_signed_auth_msg(&pki, &nonce, None);
        let anchors = AuthTrustAnchors {
            root_ca_ders: vec![pki.root_der],
            allow_expired_intermediates: false,
        };

        verify_auth_message(&msg, &nonce, &pki.peer_tls_der, &anchors)
            .expect("valid chain and signature should pass");
    }

    #[test]
    fn rejects_mismatched_nonce() {
        let pki = build_test_pki(false, 100);
        let (nonce, _) = build_challenge().unwrap();
        let mut wrong_nonce = nonce.clone();
        wrong_nonce[0] ^= 0xFF;

        let msg = build_signed_auth_msg(&pki, &wrong_nonce, None);
        let anchors = AuthTrustAnchors {
            root_ca_ders: vec![pki.root_der],
            allow_expired_intermediates: false,
        };

        let err = verify_auth_message(&msg, &nonce, &pki.peer_tls_der, &anchors).unwrap_err();
        assert!(err.to_string().contains("sender_nonce mismatch"));
    }

    #[test]
    fn rejects_untrusted_root_ca() {
        let pki = build_test_pki(false, 100);
        let other_pki = build_test_pki(false, 200);
        let (nonce, _) = build_challenge().unwrap();
        let msg = build_signed_auth_msg(&pki, &nonce, None);
        let anchors = AuthTrustAnchors {
            root_ca_ders: vec![other_pki.root_der],
            allow_expired_intermediates: false,
        };

        assert!(verify_auth_message(&msg, &nonce, &pki.peer_tls_der, &anchors).is_err());
    }

    #[test]
    fn expired_intermediate_respects_policy_flag() {
        let pki = build_test_pki(true, 100);
        let (nonce, _) = build_challenge().unwrap();
        let msg = build_signed_auth_msg(&pki, &nonce, None);

        let strict_anchors = AuthTrustAnchors {
            root_ca_ders: vec![pki.root_der.clone()],
            allow_expired_intermediates: false,
        };
        assert!(verify_auth_message(&msg, &nonce, &pki.peer_tls_der, &strict_anchors).is_err());

        let legacy_anchors = AuthTrustAnchors {
            root_ca_ders: vec![pki.root_der],
            allow_expired_intermediates: true,
        };
        verify_auth_message(&msg, &nonce, &pki.peer_tls_der, &legacy_anchors)
            .expect("legacy override should accept expired intermediate CA");
    }

    #[test]
    fn crl_allows_clean_device_and_blocks_revoked_spki_or_serial() {
        let pki = build_test_pki(false, 500);
        let (nonce, _) = build_challenge().unwrap();
        let now_u64 = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();

        let anchors = AuthTrustAnchors {
            root_ca_ders: vec![pki.root_der.clone()],
            allow_expired_intermediates: false,
        };

        // 1. Clean CRL (serial 500 is outside revoked range 10..=20)
        let clean_crl = build_signed_crl(
            &pki,
            TbsCrl {
                version: Some(1),
                not_before_seconds: Some(now_u64 - 3600),
                not_after_seconds: Some(now_u64 + 3600),
                revoked_public_key_hashes: vec![],
                revoked_serial_number_ranges: vec![SerialNumberRange {
                    issuer_public_key_hash: Some(vec![0xAA; 32]),
                    first_serial_number: Some(10),
                    last_serial_number: Some(20),
                }],
            },
        );
        let clean_msg = build_signed_auth_msg(&pki, &nonce, Some(clean_crl));
        verify_auth_message(&clean_msg, &nonce, &pki.peer_tls_der, &anchors)
            .expect("unrevoked device should pass CRL check");

        // 2. Revoked leaf SPKI SHA-256 hash
        let (_, leaf_x509) = X509Certificate::from_der(&pki.leaf_der).unwrap();
        let leaf_spki_hash =
            ring::digest::digest(&ring::digest::SHA256, leaf_x509.public_key().raw);

        let revoked_spki_crl = build_signed_crl(
            &pki,
            TbsCrl {
                version: Some(1),
                not_before_seconds: Some(now_u64 - 3600),
                not_after_seconds: Some(now_u64 + 3600),
                revoked_public_key_hashes: vec![leaf_spki_hash.as_ref().to_vec()],
                revoked_serial_number_ranges: vec![],
            },
        );
        let revoked_spki_msg = build_signed_auth_msg(&pki, &nonce, Some(revoked_spki_crl));
        let err =
            verify_auth_message(&revoked_spki_msg, &nonce, &pki.peer_tls_der, &anchors).unwrap_err();
        assert!(err.to_string().contains("revoked by CastCRL"));

        // 3. Revoked serial number range scoped to intermediate CA SPKI hash
        let (_, ica_x509) = X509Certificate::from_der(&pki.ica_der).unwrap();
        let ica_spki_hash =
            ring::digest::digest(&ring::digest::SHA256, ica_x509.public_key().raw);

        let revoked_serial_crl = build_signed_crl(
            &pki,
            TbsCrl {
                version: Some(1),
                not_before_seconds: Some(now_u64 - 3600),
                not_after_seconds: Some(now_u64 + 3600),
                revoked_public_key_hashes: vec![],
                revoked_serial_number_ranges: vec![SerialNumberRange {
                    issuer_public_key_hash: Some(ica_spki_hash.as_ref().to_vec()),
                    first_serial_number: Some(450),
                    last_serial_number: Some(550),
                }],
            },
        );
        let revoked_serial_msg = build_signed_auth_msg(&pki, &nonce, Some(revoked_serial_crl));
        let err = verify_auth_message(&revoked_serial_msg, &nonce, &pki.peer_tls_der, &anchors)
            .unwrap_err();
        assert!(err.to_string().contains("serial 500 is revoked"));
    }
}