use crate::crypto::{Key, random, sha256};
use ring::{rand::SystemRandom, signature::*};

/// This PC's own key pair with the bare certificate TLS needs to carry it.
/// The certificate proves nothing by itself; the other side pins the public key.
#[derive(Clone)]
pub struct Identity {
    pub cert: Vec<u8>,
    pub key: Vec<u8>,
}

fn tlv(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let body = parts.concat();
    let mut out = vec![tag];
    match body.len() {
        n @ 0..=127 => out.push(n as u8),
        n @ 128..=255 => out.extend([0x81, n as u8]),
        n => out.extend([0x82, (n >> 8) as u8, n as u8]),
    }
    out.extend(body);
    out
}
fn seq(parts: &[&[u8]]) -> Vec<u8> { tlv(0x30, parts) }

const OID_ECDSA_SHA256: &[u8] = &[0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02];
const OID_COMMON_NAME: &[u8] = &[0x06, 0x03, 0x55, 0x04, 0x03];
const P256: &[u8] = &[
    0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07,
];

impl Identity {
    pub fn create() -> Self {
        let rng = SystemRandom::new();
        let key = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).unwrap().as_ref().to_vec();
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &key, &rng).unwrap();

        let spki = seq(&[&seq(&[P256]), &tlv(0x03, &[&[0], pair.public_key().as_ref()])]);
        let mut serial: [u8; 16] = random();
        serial[0] = serial[0] & 0x7f | 0x40;
        let algorithm = seq(&[OID_ECDSA_SHA256]);
        let name = seq(&[&tlv(0x31, &[&seq(&[OID_COMMON_NAME, &tlv(0x0c, &[b"tk-share"])])])]);
        let validity = seq(&[&tlv(0x17, &[b"200101000000Z"]), &tlv(0x18, &[b"20991231235959Z"])]);
        let version = tlv(0xa0, &[&tlv(0x02, &[&[2]])]);
        let tbs = seq(&[&version, &tlv(0x02, &[&serial]), &algorithm, &name, &validity, &name, &spki]);
        let signature = pair.sign(&rng, &tbs).unwrap();
        let cert = seq(&[&tbs, &algorithm, &tlv(0x03, &[&[0], signature.as_ref()])]);
        Self { cert, key }
    }

    pub fn fingerprint(&self) -> Key { fingerprint(&self.cert).expect("own certificate") }
}

/// SHA-256 of the public key inside a certificate.
pub fn fingerprint(cert: &[u8]) -> Option<Key> {
    let der = rustls::pki_types::CertificateDer::from(cert);
    let cert = webpki::EndEntityCert::try_from(&der).ok()?;
    Some(sha256(&[cert.subject_public_key_info().as_ref()]))
}
