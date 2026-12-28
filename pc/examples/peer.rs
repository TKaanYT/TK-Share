//! Driven by android/.../SecurityTest.kt: plays the paired PC and several attackers.
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc};
use std::time::Duration;
use std::{fs, path::PathBuf, process::exit, thread::sleep};
use tkshare::{crypto::*, discovery::Discovery, identity::Identity, pairing::Offer, protocol::*, session::*};

fn done(s: impl AsRef<str>) -> ! { println!("{}", s.as_ref()); exit(0) }

struct Ctx { dir: PathBuf, port: u16 }
impl Ctx {
    fn read(&self, n: &str) -> Vec<u8> { fs::read(self.dir.join(n)).unwrap() }
    fn identity(&self) -> Identity { Identity { cert: self.read("cert"), key: self.read("key") } }
    fn secret(&self) -> Key { self.read("secret").try_into().unwrap() }
    fn config(&self) -> Config {
        Config {
            address: SocketAddr::from((Ipv4Addr::LOCALHOST, self.port)), identity: self.identity(), secret: self.secret(),
            phone_fp: Some(self.read("phoneFp").try_into().unwrap()), name: "x".into(),
        }
    }
}
fn connect(c: Config) -> (Session, mpsc::Receiver<Event>) {
    let (tx, rx) = mpsc::channel();
    (Session::connect(c, move |e| { let _ = tx.send(e); }), rx)
}
fn outcome(rx: &mpsc::Receiver<Event>) -> String {
    for e in rx {
        match e { Event::Ready { .. } => return "ready".into(), Event::End(e) => return format!("end {e:?}"), _ => {} }
    }
    "nothing".into()
}
/// Anything but a TLS alert or handshake record that reaches a stranger is a leak.
fn silent(mut s: TcpStream) -> ! {
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut got = Vec::new();
    let _ = s.read_to_end(&mut got);
    done(if got.is_empty() || matches!(got[0], 21 | 22) { "no data" } else { "LEAK" })
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let x = Ctx { dir: a[1].clone().into(), port: a.get(2).map_or(0, |p| p.parse().unwrap()) };
    match a[0].as_str() {
        "pair" => {
            let id = Identity::create();
            let offer = Offer::new(&id.fingerprint(), "Test PC ğüş");
            for (n, b) in [("cert", &id.cert[..]), ("key", &id.key), ("secret", &offer.secret), ("pcFp", &id.fingerprint()), ("qr", offer.text.as_bytes())] {
                fs::write(x.dir.join(n), b).unwrap();
            }
            done(offer.text)
        }
        "good" => {
            let (s, rx) = connect(x.config());
            let mut out = Vec::new();
            for e in rx {
                match e {
                    Event::Ready { name, fp } => {
                        out.push(format!("ready {name} {}", verify_code(&x.identity().fingerprint(), &fp)));
                        s.send(TEXT, "merhaba".as_bytes());
                    }
                    Event::Message(VIDEO_FRAME, b) => {
                        let ok = b.iter().enumerate().all(|(i, v)| *v == (i % 251) as u8);
                        out.push(format!("video {} {}", b.len(), if ok { "ok" } else { "BAD" }));
                    }
                    Event::Message(..) => {}
                    Event::Rtt(d) => {
                        out.push(if d < Duration::from_millis(500) { "rtt ok" } else { "rtt BAD" }.into());
                        s.close();
                        sleep(Duration::from_millis(200));
                        done(out.join(" | "))
                    }
                    Event::End(e) => done(format!("{} | end {e:?}", out.join(" | "))),
                }
            }
        }
        "stranger" => done(outcome(&connect(Config { identity: Identity::create(), ..x.config() }).1)),
        "wrong-secret" => done(outcome(&connect(Config { secret: random(), ..x.config() }).1)),
        kind @ ("no-cert" | "tls12") => {
            let version: &[&rustls::SupportedProtocolVersion] = if kind == "tls12" { &[&rustls::version::TLS12] } else { &[&rustls::version::TLS13] };
            let b = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_protocol_versions(version).unwrap().dangerous().with_custom_certificate_verifier(Arc::new(Anyone));
            let c = if kind == "tls12" {
                let id = x.identity();
                b.with_client_auth_cert(vec![id.cert.into()], rustls::pki_types::PrivatePkcs8KeyDer::from(id.key).into()).unwrap()
            } else { b.with_no_client_auth() };
            let mut tls = rustls::ClientConnection::new(Arc::new(c), "phone".try_into().unwrap()).unwrap();
            let mut tcp = TcpStream::connect((Ipv4Addr::LOCALHOST, x.port)).unwrap();
            let _ = tls.writer().write_all(&random::<32>());
            let mut got = Vec::new();
            let _ = rustls::Stream::new(&mut tls, &mut tcp).read_to_end(&mut got);
            done(if got.is_empty() { "no data" } else { "LEAK" })
        }
        "garbage" => {
            let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, x.port)).unwrap();
            s.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
            silent(s)
        }
        "intruder" => {
            let (_first, rx) = connect(x.config());
            outcome(&rx);
            let bad = outcome(&connect(Config { identity: Identity::create(), ..x.config() }).1);
            for e in rx {
                match e {
                    Event::Rtt(_) => done(format!("stranger {} | first still alive", &bad[..3])),
                    Event::End(_) => done("first was kicked out"),
                    _ => {}
                }
            }
        }
        "slowloris" => {
            let idle: Vec<_> = (0..30).map(|_| TcpStream::connect((Ipv4Addr::LOCALHOST, x.port))).collect();
            sleep(Duration::from_millis(5500));
            let r = outcome(&connect(x.config()).1);
            drop(idle);
            done(r)
        }
        "tamper" => {
            let flip = Arc::new(AtomicBool::new(false));
            let proxy = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let address = proxy.local_addr().unwrap();
            let (f, port) = (flip.clone(), x.port);
            std::thread::spawn(move || {
                let (mut c, _) = proxy.accept().unwrap();
                let mut up = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
                let (mut c2, mut up2) = (c.try_clone().unwrap(), up.try_clone().unwrap());
                std::thread::spawn(move || std::io::copy(&mut c2, &mut up2));
                let mut b = [0; 4096];
                while let Ok(n @ 1..) = up.read(&mut b) {
                    if f.load(Ordering::Relaxed) { b[n - 1] ^= 1 }
                    if c.write_all(&b[..n]).is_err() { break }
                }
                let _ = c.shutdown(std::net::Shutdown::Both);
            });
            let (_s, rx) = connect(Config { address, ..x.config() });
            if outcome(&rx) != "ready" { done("never ready") }
            flip.store(true, Ordering::Relaxed);
            for e in rx { if let Event::End(_) = e { done("end after ready") } }
        }
        "discovery" => {
            let (tx, rx) = mpsc::channel();
            let (t1, t2) = (tx.clone(), tx);
            let _a = Discovery::start(&x.secret(), Some(Ipv4Addr::LOCALHOST), move |a| { let _ = t1.send(Some(a.port())); });
            let _b = Discovery::start(&random(), Some(Ipv4Addr::LOCALHOST), move |_| { let _ = t2.send(None); });
            sleep(Duration::from_millis(1500));
            let got: Vec<_> = rx.try_iter().collect();
            let port = got.iter().flatten().next().map_or("nothing".into(), |p| p.to_string());
            done(format!("paired found {port} | stranger {}", if got.contains(&None) { "ANSWER" } else { "silence" }))
        }
        other => done(format!("unknown scenario {other}")),
    }
}

/// An attacker does not care whom it talks to.
#[derive(Debug)]
struct Anyone;
impl rustls::client::danger::ServerCertVerifier for Anyone {
    fn verify_server_cert(&self, _: &rustls::pki_types::CertificateDer<'_>, _: &[rustls::pki_types::CertificateDer<'_>], _: &rustls::pki_types::ServerName<'_>, _: &[u8], _: rustls::pki_types::UnixTime)
        -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> { Ok(rustls::client::danger::ServerCertVerified::assertion()) }
    fn verify_tls12_signature(&self, _: &[u8], _: &rustls::pki_types::CertificateDer<'_>, _: &rustls::DigitallySignedStruct)
        -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> { Ok(rustls::client::danger::HandshakeSignatureValid::assertion()) }
    fn verify_tls13_signature(&self, _: &[u8], _: &rustls::pki_types::CertificateDer<'_>, _: &rustls::DigitallySignedStruct)
        -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> { Ok(rustls::client::danger::HandshakeSignatureValid::assertion()) }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> { rustls::crypto::ring::default_provider().signature_verification_algorithms.supported_schemes() }
}
