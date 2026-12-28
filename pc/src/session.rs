use crate::crypto::{Key, RecordCipher, random, session_keys};
use crate::identity::{Identity, fingerprint};
use crate::protocol::*;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, ring as provider};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, Error, SignatureScheme};
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};

const HANDSHAKE: Duration = Duration::from_secs(6);
/// Often, so the phone's Wi-Fi has no time to doze off and hold packets back.
const PING_EVERY: Duration = Duration::from_millis(100);
const SILENCE: Duration = Duration::from_secs(6);

pub struct Config {
    pub address: SocketAddr,
    pub identity: Identity,
    pub secret: Key,
    /// Known after pairing. While pairing, the QR secret alone proves the phone.
    pub phone_fp: Option<Key>,
    pub name: String,
}

#[derive(Debug, PartialEq)]
pub enum End { Bye, WrongPhone, Failed(String) }

pub enum Event {
    /// The phone has proved its key and that it saw the QR code.
    Ready { name: String, fp: Key },
    Message(u8, Vec<u8>),
    Rtt(Duration),
    End(End),
}

/// Accepts one key only. Public authorities mean nothing between two devices of the same person.
#[derive(Debug)]
struct Pin { expected: Option<Key>, wrong: Arc<AtomicBool>, provider: Arc<CryptoProvider> }

impl ServerCertVerifier for Pin {
    fn verify_server_cert(&self, cert: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime)
        -> Result<ServerCertVerified, Error> {
        let fp = fingerprint(cert).ok_or(Error::InvalidCertificate(CertificateError::BadEncoding))?;
        if self.expected.is_some_and(|e| e != fp) {
            self.wrong.store(true, Ordering::Relaxed);
            return Err(Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure));
        }
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("TLS 1.2 is not allowed".into()))
    }
    /// Without this check anybody could show the phone's public certificate as their own.
    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> { self.provider.signature_verification_algorithms.supported_schemes() }
}

struct Link { tls: ClientConnection, tcp: TcpStream, seal: Option<RecordCipher> }

impl Link {
    fn send(&mut self, plain: &[u8]) -> std::io::Result<()> {
        self.tls.writer().write_all(plain)?;
        self.flush()
    }
    fn flush(&mut self) -> std::io::Result<()> {
        while self.tls.wants_write() { self.tls.write_tls(&mut self.tcp)?; }
        Ok(())
    }
}

/// One connection to the phone.
/// Layer 1: TLS 1.3 with AES-256, both sides prove their pinned key.
/// Layer 2: AES-256-GCM keyed from the QR secret, which never crosses the network.
#[derive(Clone)]
pub struct Session { link: Arc<Mutex<Option<Link>>>, closed: Arc<AtomicBool> }

/// Wi-Fi may swallow the first packets to a dozing phone; new attempts get through sooner than waiting on an old one.
fn reach(to: &SocketAddr) -> std::io::Result<TcpStream> {
    for ms in [400, 600, 1000] {
        match TcpStream::connect_timeout(to, Duration::from_millis(ms)) { Err(e) if e.kind() == ErrorKind::TimedOut => {} r => return r }
    }
    TcpStream::connect_timeout(to, Duration::from_secs(2))
}

impl Session {
    pub fn connect(config: Config, events: impl Fn(Event) + Send + 'static) -> Self {
        let s = Self { link: Default::default(), closed: Default::default() };
        let me = s.clone();
        std::thread::spawn(move || {
            let wrong = Arc::new(AtomicBool::new(false));
            let end = me.run(config, &events, wrong.clone()).unwrap_or_else(|e| End::Failed(e.to_string()));
            // Lets the alert that explains a refusal leave before the socket closes.
            if let Some(l) = me.link.lock().unwrap().take() { let _ = l.tcp.shutdown(Shutdown::Both); }
            // Closed by us: nobody is waiting for the news.
            if !me.closed.swap(true, Ordering::Relaxed) {
                events(Event::End(if wrong.load(Ordering::Relaxed) { End::WrongPhone } else { end }));
            }
        });
        s
    }

    pub fn send(&self, kind: u8, body: &[u8]) {
        if let Some(l) = self.link.lock().unwrap().as_mut() && let Some(c) = l.seal.as_mut() {
            let record = c.seal(kind, body);
            if l.send(&record).is_err() { let _ = l.tcp.shutdown(Shutdown::Both); }
        }
    }

    pub fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
        if let Some(l) = self.link.lock().unwrap().as_mut() {
            l.tls.send_close_notify();
            let _ = l.flush();
            let _ = l.tcp.shutdown(Shutdown::Both);
        }
    }

    fn run(&self, c: Config, events: &impl Fn(Event), wrong: Arc<AtomicBool>) -> std::io::Result<End> {
        let bad = |why: &str| std::io::Error::new(ErrorKind::InvalidData, why.to_string());
        let pc_fp = c.identity.fingerprint();
        // Quantum computers threaten only this outer layer; the inner one uses a shared 256-bit secret.
        #[allow(deprecated)]
        let provider = Arc::new(CryptoProvider {
            cipher_suites: vec![provider::cipher_suite::TLS13_AES_256_GCM_SHA384],
            ..provider::default_provider()
        });
        let mut tls = ClientConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13]).map_err(std::io::Error::other)?
            .dangerous().with_custom_certificate_verifier(Arc::new(Pin { expected: c.phone_fp, wrong, provider }))
            .with_client_auth_cert(vec![c.identity.cert.into()], PrivatePkcs8KeyDer::from(c.identity.key).into())
            .map_err(std::io::Error::other)?;
        tls.resumption = rustls::client::Resumption::disabled();
        let tls = ClientConnection::new(Arc::new(tls), ServerName::IpAddress(c.address.ip().into())).map_err(std::io::Error::other)?;

        let started = Instant::now();
        let mut tcp = reach(&c.address)?;
        tcp.set_nodelay(true)?;
        tcp.set_read_timeout(Some(Duration::from_millis(50)))?;
        tcp.set_write_timeout(Some(Duration::from_secs(5)))?;
        let mut link = Link { tls, tcp: tcp.try_clone()?, seal: None };
        link.flush()?;
        *self.link.lock().unwrap() = Some(link);

        let pc_nonce: Key = random();
        let mut nonce_sent = false;
        let mut phone_fp = [0; 32];
        let mut opener: Option<RecordCipher> = None;
        let mut ready = false;
        let (mut last_seen, mut last_ping) = (started, started);
        let mut wire = vec![0; 64 * 1024];
        let mut plain: Vec<u8> = Vec::new();

        loop {
            if self.closed.load(Ordering::Relaxed) { return Ok(End::Bye) }
            match tcp.read(&mut wire) {
                Ok(0) => return Err(bad("closed")),
                Ok(n) => {
                    let mut guard = self.link.lock().unwrap();
                    let l = guard.as_mut().ok_or_else(|| bad("closed"))?;
                    let mut rest = &wire[..n];
                    while !rest.is_empty() {
                        l.tls.read_tls(&mut rest)?;
                        let state = l.tls.process_new_packets();
                        let _ = l.flush();
                        let have = state.map_err(std::io::Error::other)?.plaintext_bytes_to_read();
                        let at = plain.len();
                        plain.resize(at + have, 0);
                        l.tls.reader().read_exact(&mut plain[at..])?;
                    }
                    if !nonce_sent && !l.tls.is_handshaking() {
                        let cert = l.tls.peer_certificates().and_then(|c| c.first()).ok_or_else(|| bad("no certificate"))?;
                        phone_fp = fingerprint(cert).ok_or_else(|| bad("certificate"))?;
                        l.send(&pc_nonce)?;
                        nonce_sent = true;
                    }
                    if opener.is_none() && nonce_sent && plain.len() >= 32 {
                        let phone_nonce: Key = plain[..32].try_into().unwrap();
                        plain.drain(..32);
                        let (to_phone, to_pc) = session_keys(&c.secret, &pc_nonce, &phone_nonce, &pc_fp, &phone_fp);
                        opener = Some(RecordCipher::new(&to_pc));
                        let mut seal = RecordCipher::new(&to_phone);
                        let hello = [&[VERSION], c.name.as_bytes()].concat();
                        l.send(&seal.seal(HELLO, &hello))?;
                        l.seal = Some(seal);
                    }
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(e) => return Err(e),
            }

            let mut used = 0;
            while let (Some(open), Some(head)) = (&mut opener, plain.get(used..used + 4)) {
                let n = u32::from_be_bytes(head.try_into().unwrap()) as usize;
                if !(17..=MAX_FROM_PHONE).contains(&n) { return Err(bad("length")) }
                let Some(record) = plain.get(used + 4..used + 4 + n) else { break };
                let (kind, body) = open.open(record.to_vec()).ok_or_else(|| bad("secret"))?;
                used += 4 + n;
                last_seen = Instant::now();
                match kind {
                    HELLO if !ready && body.first() == Some(&VERSION) => {
                        ready = true;
                        let name = String::from_utf8_lossy(&body[1..]).chars().filter(|c| !c.is_control()).take(40).collect();
                        events(Event::Ready { name, fp: phone_fp });
                    }
                    _ if !ready => return Err(bad("version")),
                    PONG => if let Ok(b) = body.try_into() {
                        let sent = Duration::from_nanos(u64::from_be_bytes(b));
                        events(Event::Rtt(started.elapsed().saturating_sub(sent)));
                    },
                    BYE => return Ok(End::Bye),
                    _ => events(Event::Message(kind, body)),
                }
            }
            plain.drain(..used);

            let now = Instant::now();
            if !ready && now - started > HANDSHAKE { return Err(bad("timeout")) }
            if ready && now - last_seen > SILENCE { return Err(bad("silent")) }
            if ready && now - last_ping > PING_EVERY {
                last_ping = now;
                self.send(PING, &(started.elapsed().as_nanos() as u64).to_be_bytes());
            }
        }
    }
}
