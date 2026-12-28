use base64::{Engine, engine::general_purpose::STANDARD as B64};
use std::{fs, net::Ipv4Addr, path::PathBuf};
use tkshare::{crypto::Key, identity::Identity};
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::*;
use windows::core::{Result, w};

#[derive(Clone)]
pub struct Phone { pub name: String, pub host: Option<Ipv4Addr>, pub fp: Key, pub secret: Key, pub muted: bool,
    /// The owner said no to adding control; it is not offered by itself again.
    pub declined: bool }

/// Keys on disk, encrypted by Windows for this user account (DPAPI).
pub struct Store { path: PathBuf, pub identity: Identity, pub phone: Option<Phone> }

impl Store {
    pub fn open(dir: PathBuf) -> Result<Self> {
        let path = dir.join("store.bin");
        if let Some((identity, phone)) = fs::read(&path).ok().and_then(|b| crypt(&b, false).ok()).and_then(|b| decode(&b)) {
            return Ok(Self { path, identity, phone });
        }
        let s = Self { path, identity: Identity::create(), phone: None };
        s.save()?;
        Ok(s)
    }

    pub fn save(&self) -> Result<()> {
        let mut fields = vec![B64.encode(&self.identity.cert), B64.encode(&self.identity.key)];
        if let Some(p) = &self.phone {
            fields.extend([B64.encode(p.secret), B64.encode(p.fp), B64.encode(&p.name), p.host.map(|h| h.to_string()).unwrap_or_default(), (p.muted as u8).to_string(), (p.declined as u8).to_string()]);
        }
        let sealed = crypt(fields.join("\n").as_bytes(), true)?;
        let new = self.path.with_extension("new");
        fs::create_dir_all(self.path.parent().unwrap())?;
        fs::write(&new, sealed)?;
        fs::rename(new, &self.path)?;
        Ok(())
    }
}

fn decode(b: &[u8]) -> Option<(Identity, Option<Phone>)> {
    let text = std::str::from_utf8(b).ok()?;
    let f: Vec<&str> = text.split('\n').collect();
    let raw = |i: usize| f.get(i).and_then(|s| B64.decode(s).ok());
    let identity = Identity { cert: raw(0)?, key: raw(1)? };
    tkshare::identity::fingerprint(&identity.cert)?;
    let phone = (|| Some(Phone {
        secret: raw(2)?.try_into().ok()?, fp: raw(3)?.try_into().ok()?,
        name: String::from_utf8(raw(4)?).ok()?, host: f.get(5)?.parse().ok(), muted: f.get(6) == Some(&"1"), declined: f.get(7) == Some(&"1"),
    }))();
    Some((identity, phone))
}

fn crypt(data: &[u8], protect: bool) -> Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if protect { CryptProtectData(&input, w!("TK Share"), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)? }
        else { CryptUnprotectData(&input, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)? }
        let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(out.pbData as _)));
        Ok(v)
    }
}
