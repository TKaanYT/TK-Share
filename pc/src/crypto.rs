use ring::{aead, digest, hkdf, hmac, rand, rand::SecureRandom};

const LABEL: &[u8] = b"tk-share/1/";

pub type Key = [u8; 32];

pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    // Without system randomness nothing here is safe, so stopping is the only right answer.
    rand::SystemRandom::new().fill(&mut b).expect("system randomness");
    b
}

pub fn sha256(parts: &[&[u8]]) -> Key {
    let mut c = digest::Context::new(&digest::SHA256);
    parts.iter().for_each(|p| c.update(p));
    c.finish().as_ref().try_into().unwrap()
}

pub fn derive(secret: &Key, salt: &[u8], info: &str) -> Key {
    let mut out = [0; 32];
    hkdf::Salt::new(hkdf::HKDF_SHA256, salt)
        .extract(secret)
        .expand(&[LABEL, info.as_bytes()], hkdf::HKDF_SHA256)
        .and_then(|okm| okm.fill(&mut out))
        .unwrap();
    out
}

pub fn mac(key: &Key, parts: &[&[u8]]) -> Key {
    let mut c = hmac::Context::with_key(&hmac::Key::new(hmac::HMAC_SHA256, key));
    parts.iter().for_each(|p| c.update(p));
    c.sign().as_ref().try_into().unwrap()
}

/// Constant time.
pub fn mac_ok(key: &Key, message: &[u8], tag: &[u8]) -> bool {
    hmac::verify(&hmac::Key::new(hmac::HMAC_SHA256, key), message, tag).is_ok()
}

/// Six digits both screens show, so a person can check that the two ends are the same pair.
pub fn verify_code(pc_fp: &Key, phone_fp: &Key) -> String {
    let h = sha256(&[LABEL, b"code", pc_fp, phone_fp]);
    let n = u32::from_be_bytes(h[..4].try_into().unwrap()) % 1_000_000;
    format!("{:03} {:03}", n / 1000, n % 1000)
}

/// AES-256-GCM with a counter nonce: a replayed, reordered or altered record fails to open.
pub struct RecordCipher {
    key: aead::LessSafeKey,
    counter: u64,
}

impl RecordCipher {
    pub fn new(key: &Key) -> Self {
        let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_256_GCM, key).unwrap());
        Self { key, counter: 0 }
    }

    fn nonce(&mut self) -> aead::Nonce {
        let mut n = [0; 12];
        n[4..].copy_from_slice(&self.counter.to_be_bytes());
        self.counter += 1;
        aead::Nonce::assume_unique_for_key(n)
    }

    /// Length prefix + ciphertext + tag.
    pub fn seal(&mut self, kind: u8, body: &[u8]) -> Vec<u8> {
        let nonce = self.nonce();
        let mut out = Vec::with_capacity(4 + 1 + body.len() + 16);
        out.extend(((1 + body.len() + 16) as u32).to_be_bytes());
        out.push(kind);
        out.extend(body);
        let tag = self.key.seal_in_place_separate_tag(nonce, aead::Aad::empty(), &mut out[4..]).unwrap();
        out.extend(tag.as_ref());
        out
    }

    /// Kind and body, or nothing if the record is not exactly the one the other side sent next.
    pub fn open(&mut self, mut sealed: Vec<u8>) -> Option<(u8, Vec<u8>)> {
        let nonce = self.nonce();
        let n = self.key.open_in_place(nonce, aead::Aad::empty(), &mut sealed).ok()?.len();
        sealed.truncate(n);
        let kind = *sealed.first()?;
        sealed.remove(0);
        Some((kind, sealed))
    }
}

/// Keys of the inner layer. They need the QR secret, so breaking TLS alone reveals nothing.
pub fn session_keys(secret: &Key, pc_nonce: &Key, phone_nonce: &Key, pc_fp: &Key, phone_fp: &Key) -> (Key, Key) {
    let salt = sha256(&[pc_nonce, phone_nonce, pc_fp, phone_fp]);
    (derive(secret, &salt, "pc>phone"), derive(secret, &salt, "phone>pc"))
}
