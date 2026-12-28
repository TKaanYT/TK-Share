//! The PC against somebody pretending to be the phone (fake Wi-Fi, man in the middle).
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::sync::{Arc, mpsc};
use tkshare::{crypto::*, identity::Identity, protocol::*, session::*};

#[derive(Debug)]
struct AnyClient;
impl ClientCertVerifier for AnyClient {
    fn root_hint_subjects(&self) -> &[rustls::DistinguishedName] { &[] }
    fn verify_client_cert(&self, _: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: UnixTime) -> Result<ClientCertVerified, rustls::Error> { Ok(ClientCertVerified::assertion()) }
    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &rustls::DigitallySignedStruct) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> { Ok(rustls::client::danger::HandshakeSignatureValid::assertion()) }
    fn verify_tls13_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &rustls::DigitallySignedStruct) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> { Ok(rustls::client::danger::HandshakeSignatureValid::assertion()) }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> { rustls::crypto::ring::default_provider().signature_verification_algorithms.supported_schemes() }
}

/// `shown` is the certificate it presents, `key` the private key it really has.
struct Double { shown: Vec<u8>, key: Vec<u8>, knows: Key, tls12: bool }

fn attempt(d: Double, secret: Key, expected: Option<Key>) -> Result<(), End> {
    let pc = Identity::create();
    let (pc_fp, phone_fp) = (pc.fingerprint(), tkshare::identity::fingerprint(&d.shown).unwrap());
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address: SocketAddr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let key = provider.key_provider.load_private_key(PrivatePkcs8KeyDer::from(d.key).into()).unwrap();
        let resolver = rustls::sign::SingleCertAndKey::from(rustls::sign::CertifiedKey::new(vec![d.shown.into()], key));
        let versions: &[&rustls::SupportedProtocolVersion] = if d.tls12 { &[&rustls::version::TLS12] } else { &[&rustls::version::TLS13] };
        let config = rustls::ServerConfig::builder_with_provider(provider).with_protocol_versions(versions).unwrap()
            .with_client_cert_verifier(Arc::new(AnyClient)).with_cert_resolver(Arc::new(resolver));
        let mut tls = rustls::ServerConnection::new(Arc::new(config)).unwrap();
        let (mut tcp, _) = listener.accept().unwrap();
        let mut s = rustls::Stream::new(&mut tls, &mut tcp);
        let mut pc_nonce: Key = [0; 32];
        if s.read_exact(&mut pc_nonce).is_err() { return }
        let mine: Key = random();
        let (_, to_pc) = session_keys(&d.knows, &pc_nonce, &mine, &pc_fp, &phone_fp);
        let _ = s.write_all(&mine);
        let _ = s.write_all(&RecordCipher::new(&to_pc).seal(HELLO, b"\x01Fake"));
        let _ = s.read(&mut [0; 1024]);
    });
    let (tx, rx) = mpsc::channel();
    let _s = Session::connect(Config { address, identity: pc, secret, phone_fp: expected, name: "PC".into() }, move |e| { let _ = tx.send(e); });
    for e in rx { match e { Event::Ready { .. } => return Ok(()), Event::End(e) => return Err(e), _ => {} } }
    unreachable!()
}
fn own(id: &Identity, knows: Key) -> Double { Double { shown: id.cert.clone(), key: id.key.clone(), knows, tls12: false } }

#[test] fn the_double_works_as_the_real_phone() {
    let (phone, secret) = (Identity::create(), random());
    assert_eq!(attempt(own(&phone, secret), secret, Some(phone.fingerprint())), Ok(()));
    assert_eq!(attempt(own(&phone, secret), secret, None), Ok(()));
}
#[test] fn fake_phone_is_refused_even_with_the_stolen_secret() {
    let secret = random();
    assert_eq!(attempt(own(&Identity::create(), secret), secret, Some(Identity::create().fingerprint())), Err(End::WrongPhone));
}
#[test] fn copied_certificate_without_its_key_is_refused() {
    let (phone, thief, secret) = (Identity::create(), Identity::create(), random());
    let d = Double { shown: phone.cert.clone(), key: thief.key, knows: secret, tls12: false };
    assert!(attempt(d, secret, Some(phone.fingerprint())).is_err());
}
#[test] fn fake_phone_during_pairing_is_refused_because_it_never_saw_the_qr() {
    assert_eq!(attempt(own(&Identity::create(), random()), random(), None), Err(End::Failed("secret".into())));
}
#[test] fn old_tls_is_refused() {
    let (phone, secret) = (Identity::create(), random());
    assert!(attempt(Double { tls12: true, ..own(&phone, secret) }, secret, None).is_err());
}
#[test] fn replayed_reordered_or_altered_records_do_not_open() {
    let key = random();
    let mut s = RecordCipher::new(&key);
    let a = s.seal(1, b"a")[4..].to_vec();
    let b = s.seal(1, b"b")[4..].to_vec();
    let mut o = RecordCipher::new(&key);
    assert_eq!(o.open(a.clone()), Some((1, b"a".to_vec())));
    assert_eq!(o.open(a.clone()), None);
    assert_eq!(RecordCipher::new(&key).open(b), None);
    let mut c = a; c[0] ^= 1;
    assert_eq!(RecordCipher::new(&key).open(c), None);
}
