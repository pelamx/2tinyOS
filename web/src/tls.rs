//! Encrypted connections: TLS 1.3 by rustls, with the ciphers of the RustCrypto project.

use core::time::Duration;

use chacha20poly1305::{AeadInOut, ChaCha20Poly1305, KeyInit};
use hkdf::hmac::{Hmac, Mac};
use rsa::signature::hazmat::PrehashVerifier;
use rsa::{BoxedUint, pkcs1v15, pss};
use rustls::client::UnbufferedClientConnection;
use rustls::crypto::cipher::{
    AeadKey, InboundOpaqueMessage, InboundPlainMessage, Iv, MessageDecrypter, MessageEncrypter, Nonce,
    OutboundOpaqueMessage, OutboundPlainMessage, PrefixedPayload, Tls13AeadAlgorithm, UnsupportedOperationError,
    make_tls13_aad,
};
use rustls::crypto::tls13::HkdfUsingHmac;
use rustls::crypto::{
    ActiveKeyExchange, CryptoProvider, GetRandomFailed, KeyProvider, SecureRandom, SharedSecret, SupportedKxGroup,
    WebPkiSupportedAlgorithms, hash, hmac,
};
use rustls::pki_types::{
    AlgorithmIdentifier, InvalidSignature, PrivateKeyDer, ServerName, SignatureVerificationAlgorithm, UnixTime, alg_id,
};
use rustls::sign::SigningKey;
use rustls::time_provider::TimeProvider;
use rustls::unbuffered::{ConnectionState, UnbufferedStatus};
use rustls::{
    CertificateError, CipherSuite, CipherSuiteCommon, ClientConfig, ConnectionTrafficSecrets, ContentType, Error,
    NamedGroup, PeerMisbehaved, ProtocolVersion, RootCertStore, SignatureScheme, SupportedCipherSuite,
    Tls13CipherSuite,
};
use sha2::{Digest, Sha256, Sha384, Sha512};
use x25519_dalek::{PublicKey, StaticSecret};

use crate::net::{Connection, Result};
use crate::sys::alloc::{boxed::Box, sync::Arc, vec, vec::Vec};
use crate::sys;

/// Sends a request over the connection and passes the answer on, piece by piece.
pub fn exchange(
    connection: &mut Connection,
    name: &str,
    request: &[u8],
    mut take: impl FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    let name = ServerName::try_from(name).map_err(|_| "geçersiz adres")?.to_owned();
    let roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    let config = ClientConfig::builder_with_details(Arc::new(provider()), Arc::new(Clock))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(explain)?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let mut tls = UnbufferedClientConnection::new(Arc::new(config), name).map_err(explain)?;
    let mut outgoing = Vec::new();
    // Longer than any message we send.
    let mut buffer = vec![0; request.len() + 4096];
    let mut is_sent = false;
    loop {
        let mut must_send = false;
        let mut must_receive = false;
        let UnbufferedStatus { mut discard, state } = tls.process_tls_records(&mut connection.incoming);
        match state.map_err(explain)? {
            ConnectionState::EncodeTlsData(mut state) => {
                let len = state.encode(&mut buffer).map_err(|_| BROKEN)?;
                outgoing.extend_from_slice(&buffer[..len]);
            }
            ConnectionState::TransmitTlsData(state) => {
                state.done();
                must_send = true;
            }
            ConnectionState::WriteTraffic(mut state) if !is_sent => {
                let len = state.encrypt(request, &mut buffer).map_err(|_| BROKEN)?;
                outgoing.extend_from_slice(&buffer[..len]);
                is_sent = true;
                must_send = true;
            }
            ConnectionState::BlockedHandshake | ConnectionState::WriteTraffic(_) => must_receive = true,
            ConnectionState::ReadTraffic(mut state) => {
                while let Some(record) = state.next_record() {
                    let record = record.map_err(explain)?;
                    discard += record.discard;
                    take(record.payload)?;
                }
            }
            ConnectionState::PeerClosed | ConnectionState::Closed => return Ok(()),
            _ => return Err(BROKEN),
        }
        connection.incoming.drain(..discard);
        if must_send {
            connection.send(&outgoing)?;
            outgoing.clear();
        }
        // An attacker can cut the connection, but cannot fake the goodbye that PeerClosed stands for.
        if must_receive && !connection.receive()? && connection.incoming.is_empty() {
            return Err("bağlantı erken kapandı, sayfa eksik olabilir");
        }
    }
}

const BROKEN: &str = "güvenli bağlantı kurulamadı";

fn explain(error: Error) -> &'static str {
    match error {
        Error::InvalidCertificate(
            CertificateError::Expired
            | CertificateError::ExpiredContext { .. }
            | CertificateError::NotValidYet
            | CertificateError::NotValidYetContext { .. },
        ) => "sertifikanın süresi geçerli değil (saat doğru mu? date yaz)",
        Error::InvalidCertificate(_) => "sunucunun kimliği doğrulanamadı, bağlantı kesildi",
        Error::PeerIncompatible(_) | Error::AlertReceived(_) => "sunucu bu şifrelemeyi desteklemiyor",
        _ => BROKEN,
    }
}

fn provider() -> CryptoProvider {
    CryptoProvider {
        // shortcut: no AES, which TLS lets servers insist on; add aes-gcm when a needed site refuses
        cipher_suites: vec![SupportedCipherSuite::Tls13(&SUITE)],
        kx_groups: vec![&X25519],
        signature_verification_algorithms: SIGNATURES,
        secure_random: &Random,
        key_provider: &NoKeys,
    }
}

static SUITE: Tls13CipherSuite = Tls13CipherSuite {
    common: CipherSuiteCommon {
        suite: CipherSuite::TLS13_CHACHA20_POLY1305_SHA256,
        hash_provider: &Hash,
        confidentiality_limit: u64::MAX,
    },
    hkdf_provider: &HkdfUsingHmac(&HmacSha256),
    aead_alg: &ChaCha,
    quic: None,
};

#[derive(Debug)]
struct Clock;

impl TimeProvider for Clock {
    // The clock shows local time, so the end of a certificate is off by up to 14 hours.
    fn current_time(&self) -> Option<UnixTime> {
        Some(UnixTime::since_unix_epoch(Duration::from_secs(sys::time()? as u64)))
    }
}

#[derive(Debug)]
struct Random;

impl SecureRandom for Random {
    fn fill(&self, buf: &mut [u8]) -> core::result::Result<(), GetRandomFailed> {
        sys::random(buf).map_err(|_| GetRandomFailed)
    }
}

/// We never prove who we are.
#[derive(Debug)]
struct NoKeys;

impl KeyProvider for NoKeys {
    fn load_private_key(&self, _: PrivateKeyDer<'static>) -> core::result::Result<Arc<dyn SigningKey>, Error> {
        Err(Error::General("no keys".into()))
    }
}

struct Hash;

impl hash::Hash for Hash {
    fn start(&self) -> Box<dyn hash::Context> {
        Box::new(HashContext(Sha256::new()))
    }

    fn hash(&self, data: &[u8]) -> hash::Output {
        hash::Output::new(&Sha256::digest(data))
    }

    fn output_len(&self) -> usize {
        32
    }

    fn algorithm(&self) -> hash::HashAlgorithm {
        hash::HashAlgorithm::SHA256
    }
}

struct HashContext(Sha256);

impl hash::Context for HashContext {
    fn fork_finish(&self) -> hash::Output {
        hash::Output::new(&self.0.clone().finalize())
    }

    fn fork(&self) -> Box<dyn hash::Context> {
        Box::new(HashContext(self.0.clone()))
    }

    fn finish(self: Box<Self>) -> hash::Output {
        hash::Output::new(&self.0.finalize())
    }

    fn update(&mut self, data: &[u8]) {
        self.0.update(data);
    }
}

struct HmacSha256;

impl hmac::Hmac for HmacSha256 {
    fn with_key(&self, key: &[u8]) -> Box<dyn hmac::Key> {
        // HMAC takes keys of any length.
        Box::new(HmacKey(<Hmac<Sha256> as KeyInit>::new_from_slice(key).unwrap()))
    }

    fn hash_output_len(&self) -> usize {
        32
    }
}

struct HmacKey(Hmac<Sha256>);

impl hmac::Key for HmacKey {
    fn sign_concat(&self, first: &[u8], middle: &[&[u8]], last: &[u8]) -> hmac::Tag {
        let mut mac = self.0.clone();
        mac.update(first);
        middle.iter().for_each(|part| mac.update(part));
        mac.update(last);
        hmac::Tag::new(&mac.finalize().into_bytes())
    }

    fn tag_len(&self) -> usize {
        32
    }
}

const TAG: usize = 16;

struct ChaCha;

impl Tls13AeadAlgorithm for ChaCha {
    fn encrypter(&self, key: AeadKey, iv: Iv) -> Box<dyn MessageEncrypter> {
        Box::new(Cipher::new(key, iv))
    }

    fn decrypter(&self, key: AeadKey, iv: Iv) -> Box<dyn MessageDecrypter> {
        Box::new(Cipher::new(key, iv))
    }

    fn key_len(&self) -> usize {
        32
    }

    fn extract_keys(
        &self,
        _: AeadKey,
        _: Iv,
    ) -> core::result::Result<ConnectionTrafficSecrets, UnsupportedOperationError> {
        Err(UnsupportedOperationError)
    }
}

struct Cipher {
    cipher: ChaCha20Poly1305,
    iv: Iv,
}

impl Cipher {
    fn new(key: AeadKey, iv: Iv) -> Cipher {
        // rustls makes the key as long as key_len says.
        Cipher { cipher: ChaCha20Poly1305::new_from_slice(key.as_ref()).unwrap(), iv }
    }
}

impl MessageEncrypter for Cipher {
    fn encrypt(
        &mut self,
        message: OutboundPlainMessage<'_>,
        sequence: u64,
    ) -> core::result::Result<OutboundOpaqueMessage, Error> {
        let len = self.encrypted_payload_len(message.payload.len());
        let mut payload = PrefixedPayload::with_capacity(len);
        payload.extend_from_chunks(&message.payload);
        payload.extend_from_slice(&[message.typ.into()]);
        let nonce = Nonce::new(&self.iv, sequence).0.into();
        let tag = self
            .cipher
            .encrypt_inout_detached(&nonce, &make_tls13_aad(len), payload.as_mut().into())
            .map_err(|_| Error::EncryptError)?;
        payload.extend_from_slice(&tag);
        // TLS 1.3 disguises its records as those of 1.2.
        Ok(OutboundOpaqueMessage::new(ContentType::ApplicationData, ProtocolVersion::TLSv1_2, payload))
    }

    fn encrypted_payload_len(&self, len: usize) -> usize {
        len + 1 + TAG
    }
}

impl MessageDecrypter for Cipher {
    fn decrypt<'a>(
        &mut self,
        mut message: InboundOpaqueMessage<'a>,
        sequence: u64,
    ) -> core::result::Result<InboundPlainMessage<'a>, Error> {
        let len = message.payload.len();
        let (data, tag) = message.payload.split_last_chunk_mut::<TAG>().ok_or(Error::DecryptError)?;
        let nonce = Nonce::new(&self.iv, sequence).0.into();
        self.cipher
            .decrypt_inout_detached(&nonce, &make_tls13_aad(len), data.into(), &(*tag).into())
            .map_err(|_| Error::DecryptError)?;
        message.payload.truncate(len - TAG);
        message.into_tls13_unpadded_message()
    }
}

#[derive(Debug)]
struct X25519;

impl SupportedKxGroup for X25519 {
    fn start(&self) -> core::result::Result<Box<dyn ActiveKeyExchange>, Error> {
        let mut secret = [0; 32];
        sys::random(&mut secret).map_err(|_| Error::FailedToGetRandomBytes)?;
        let secret = StaticSecret::from(secret);
        Ok(Box::new(KeyExchange { public: PublicKey::from(&secret), secret }))
    }

    fn name(&self) -> NamedGroup {
        NamedGroup::X25519
    }
}

struct KeyExchange {
    secret: StaticSecret,
    public: PublicKey,
}

impl ActiveKeyExchange for KeyExchange {
    fn complete(self: Box<Self>, peer: &[u8]) -> core::result::Result<SharedSecret, Error> {
        let peer = <[u8; 32]>::try_from(peer).map_err(|_| PeerMisbehaved::InvalidKeyShare)?;
        let shared = self.secret.diffie_hellman(&PublicKey::from(peer));
        if !shared.was_contributory() {
            return Err(PeerMisbehaved::InvalidKeyShare.into());
        }
        Ok(SharedSecret::from(&shared.as_bytes()[..]))
    }

    fn pub_key(&self) -> &[u8] {
        self.public.as_bytes()
    }

    fn group(&self) -> NamedGroup {
        NamedGroup::X25519
    }
}

type Verify = fn(key: &[u8], message: &[u8], signature: &[u8]) -> Option<()>;

/// A kind of signature on certificates and on the server's side of the handshake.
struct Signature {
    key: AlgorithmIdentifier,
    signature: AlgorithmIdentifier,
    verify: Verify,
}

impl core::fmt::Debug for Signature {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        f.write_str("Signature")
    }
}

impl SignatureVerificationAlgorithm for Signature {
    fn verify_signature(
        &self,
        key: &[u8],
        message: &[u8],
        signature: &[u8],
    ) -> core::result::Result<(), InvalidSignature> {
        (self.verify)(key, message, signature).ok_or(InvalidSignature)
    }

    fn public_key_alg_id(&self) -> AlgorithmIdentifier {
        self.key
    }

    fn signature_alg_id(&self) -> AlgorithmIdentifier {
        self.signature
    }
}

macro_rules! signature {
    ($name:ident, $key:ident, $signature:ident, $verify:expr) => {
        static $name: Signature = Signature { key: alg_id::$key, signature: alg_id::$signature, verify: $verify };
    };
}

signature!(P256_SHA256, ECDSA_P256, ECDSA_SHA256, p256::<Sha256>);
signature!(P256_SHA384, ECDSA_P256, ECDSA_SHA384, p256::<Sha384>);
signature!(P384_SHA256, ECDSA_P384, ECDSA_SHA256, p384::<Sha256>);
signature!(P384_SHA384, ECDSA_P384, ECDSA_SHA384, p384::<Sha384>);
signature!(RSA_SHA256, RSA_ENCRYPTION, RSA_PKCS1_SHA256, |key, message, signature| {
    let key = pkcs1v15::VerifyingKey::<Sha256>::new(rsa_key(key)?);
    key.verify_prehash(&Sha256::digest(message), &signature.try_into().ok()?).ok()
});
signature!(RSA_SHA384, RSA_ENCRYPTION, RSA_PKCS1_SHA384, |key, message, signature| {
    let key = pkcs1v15::VerifyingKey::<Sha384>::new(rsa_key(key)?);
    key.verify_prehash(&Sha384::digest(message), &signature.try_into().ok()?).ok()
});
signature!(RSA_SHA512, RSA_ENCRYPTION, RSA_PKCS1_SHA512, |key, message, signature| {
    let key = pkcs1v15::VerifyingKey::<Sha512>::new(rsa_key(key)?);
    key.verify_prehash(&Sha512::digest(message), &signature.try_into().ok()?).ok()
});
signature!(PSS_SHA256, RSA_ENCRYPTION, RSA_PSS_SHA256, |key, message, signature| {
    let key = pss::VerifyingKey::<Sha256>::new(rsa_key(key)?);
    key.verify_prehash(&Sha256::digest(message), &signature.try_into().ok()?).ok()
});
signature!(PSS_SHA384, RSA_ENCRYPTION, RSA_PSS_SHA384, |key, message, signature| {
    let key = pss::VerifyingKey::<Sha384>::new(rsa_key(key)?);
    key.verify_prehash(&Sha384::digest(message), &signature.try_into().ok()?).ok()
});
signature!(PSS_SHA512, RSA_ENCRYPTION, RSA_PSS_SHA512, |key, message, signature| {
    let key = pss::VerifyingKey::<Sha512>::new(rsa_key(key)?);
    key.verify_prehash(&Sha512::digest(message), &signature.try_into().ok()?).ok()
});

fn p256<D: Digest>(key: &[u8], message: &[u8], signature: &[u8]) -> Option<()> {
    let key = p256::ecdsa::VerifyingKey::from_sec1_bytes(key).ok()?;
    let signature = p256::ecdsa::Signature::from_der(signature).ok()?;
    key.verify_prehash(&D::digest(message), &signature).ok()
}

fn p384<D: Digest>(key: &[u8], message: &[u8], signature: &[u8]) -> Option<()> {
    let key = p384::ecdsa::VerifyingKey::from_sec1_bytes(key).ok()?;
    let signature = p384::ecdsa::Signature::from_der(signature).ok()?;
    // The curve wants at least half its own length, which SHA-256 has.
    key.verify_prehash(&D::digest(message), &signature).ok()
}

/// Reads a key as certificates store it: a list (0x30) of two numbers (0x02).
fn rsa_key(key: &[u8]) -> Option<rsa::PublicKey> {
    /// Returns the contents of the first item and what follows it.
    fn item(kind: u8, data: &[u8]) -> Option<(&[u8], &[u8])> {
        let (&[first, len], mut rest) = data.split_first_chunk()?;
        let mut len = len as usize;
        if len >= 0x80 {
            let bytes = rest.split_off(..len - 0x80).filter(|bytes| matches!(bytes.len(), 1..=2))?;
            len = bytes.iter().fold(0, |len, &byte| len << 8 | byte as usize);
        }
        (first == kind).then_some(())?;
        rest.split_at_checked(len)
    }
    let (list, []) = item(0x30, key)? else { return None };
    let (modulus, rest) = item(2, list)?;
    let (exponent, []) = item(2, rest)? else { return None };
    let modulus = modulus.strip_prefix(&[0]).unwrap_or(modulus);
    // Shorter keys can be broken.
    if modulus.len() < 256 {
        return None;
    }
    rsa::PublicKey::new(BoxedUint::from_be_slice_vartime(modulus), BoxedUint::from_be_slice_vartime(exponent)).ok()
}

static SIGNATURES: WebPkiSupportedAlgorithms = WebPkiSupportedAlgorithms {
    all: &[
        &P256_SHA256, &P256_SHA384, &P384_SHA256, &P384_SHA384, &RSA_SHA256, &RSA_SHA384, &RSA_SHA512, &PSS_SHA256,
        &PSS_SHA384, &PSS_SHA512,
    ],
    mapping: &[
        (SignatureScheme::ECDSA_NISTP256_SHA256, &[&P256_SHA256, &P384_SHA256]),
        (SignatureScheme::ECDSA_NISTP384_SHA384, &[&P384_SHA384, &P256_SHA384]),
        (SignatureScheme::RSA_PSS_SHA256, &[&PSS_SHA256]),
        (SignatureScheme::RSA_PSS_SHA384, &[&PSS_SHA384]),
        (SignatureScheme::RSA_PSS_SHA512, &[&PSS_SHA512]),
        (SignatureScheme::RSA_PKCS1_SHA256, &[&RSA_SHA256]),
        (SignatureScheme::RSA_PKCS1_SHA384, &[&RSA_SHA384]),
        (SignatureScheme::RSA_PKCS1_SHA512, &[&RSA_SHA512]),
    ],
};
