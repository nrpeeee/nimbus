//! The pairing key exchange: OPAQUE (`opaque-ke`) with the 6-digit code as the password and both devices' certificate
//! fingerprints, as each sees them in TLS, as the identities. The code never crosses the network, each connection is
//! worth one guess, and someone relaying between two devices fails because the fingerprints differ.
//!
//! The device showing the code plays OPAQUE's server. It "registers" the code with itself for each attempt, so nothing
//! is stored.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use opaque_ke::{
    CipherSuite, ClientLogin, ClientLoginFinishParameters, ClientRegistration, ClientRegistrationFinishParameters, CredentialFinalization,
    CredentialRequest, CredentialResponse, Identifiers, Ristretto255, ServerLogin, ServerLoginParameters, ServerRegistration, ServerSetup,
    TripleDh,
};
use rand_core::OsRng;

struct Suite;

impl CipherSuite for Suite {
    type OprfCs = Ristretto255;
    type KeyExchange = TripleDh<Ristretto255, sha2::Sha512>;
    // No password stretching: the code lives for minutes and nothing derived from it is stored or can be tested offline.
    type Ksf = opaque_ke::ksf::Identity;
}

const CONTEXT: &[u8] = nimbus_sync_protocol::CONNECT_PROTOCOL.as_bytes();
const CREDENTIAL_ID: &[u8] = b"nimbus-pairing";

/// The certificate fingerprints of the device entering the code and of the one showing it.
#[derive(Clone, Copy)]
pub(super) struct Bound<'a> {
    pub client: &'a str,
    pub server: &'a str,
}

impl<'a> Bound<'a> {
    fn identifiers(self) -> Identifiers<'a> {
        Identifiers { client: Some(self.client.as_bytes()), server: Some(self.server.as_bytes()) }
    }
}

fn params(bound: Bound<'_>) -> ServerLoginParameters<'_, '_> {
    ServerLoginParameters { context: Some(CONTEXT), identifiers: bound.identifiers() }
}

fn decode(message: &str) -> Option<Vec<u8>> {
    STANDARD.decode(message).ok()
}

/// The entering device, between its first and last message.
pub(super) struct Entering(ClientLogin<Suite>);

pub(super) fn start(code: &str) -> Option<(Entering, String)> {
    let started = ClientLogin::<Suite>::start(&mut OsRng, code.as_bytes()).ok()?;
    let message = STANDARD.encode(started.message.serialize());
    Some((Entering(started.state), message))
}

impl Entering {
    /// `None` if the code is wrong, or the two devices don't see the same pair of certificates.
    pub(super) fn finish(self, code: &str, bound: Bound<'_>, reply: &str) -> Option<String> {
        let reply = CredentialResponse::<Suite>::deserialize(&decode(reply)?).ok()?;
        let parameters = ClientLoginFinishParameters::new(Some(CONTEXT), bound.identifiers(), None);
        let finished = self.0.finish(&mut OsRng, code.as_bytes(), reply, parameters).ok()?;
        Some(STANDARD.encode(finished.message.serialize()))
    }
}

/// The showing device, waiting for proof that the other one knew the code.
pub(super) struct Showing(ServerLogin<Suite>);

pub(super) fn respond(code: &str, bound: Bound<'_>, request: &str) -> Option<(Showing, String)> {
    let request = CredentialRequest::<Suite>::deserialize(&decode(request)?).ok()?;
    let mut rng = OsRng;
    let setup = ServerSetup::<Suite>::new(&mut rng);
    let registering = ClientRegistration::<Suite>::start(&mut rng, code.as_bytes()).ok()?;
    let accepted = ServerRegistration::<Suite>::start(&setup, registering.message, CREDENTIAL_ID).ok()?;
    let parameters = ClientRegistrationFinishParameters::new(bound.identifiers(), None);
    let upload = registering.state.finish(&mut rng, code.as_bytes(), accepted.message, parameters).ok()?;
    let record = ServerRegistration::<Suite>::finish(upload.message);
    let started = ServerLogin::start(&mut rng, &setup, Some(record), request, CREDENTIAL_ID, params(bound)).ok()?;
    let reply = STANDARD.encode(started.message.serialize());
    Some((Showing(started.state), reply))
}

impl Showing {
    pub(super) fn verify(self, bound: Bound<'_>, proof: &str) -> bool {
        let Some(Ok(proof)) = decode(proof).map(|p| CredentialFinalization::<Suite>::deserialize(&p)) else { return false };
        self.0.finish(proof, params(bound)).is_ok()
    }
}
