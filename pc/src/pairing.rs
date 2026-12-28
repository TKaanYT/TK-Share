use crate::crypto::{Key, random};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};

/// A QR code: one-time 256-bit secret, this PC's key fingerprint, this PC's name.
#[derive(Clone)]
pub struct Offer {
    pub secret: Key,
    pub text: String,
}

impl Offer {
    pub fn new(pc_fp: &Key, name: &str) -> Self {
        let secret = random();
        let name: String = name.chars().take(40).collect();
        let text = format!("TY1.{}.{}.{}", B64.encode(secret), B64.encode(pc_fp), B64.encode(name));
        Self { secret, text }
    }
}
