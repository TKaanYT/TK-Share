use crate::crypto::{Key, derive, mac, mac_ok, random};
use crate::protocol::DISCOVERY_PORT;
use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};

const PROBE: &[u8] = b"TYP1";
const REPLY: &[u8] = b"TYR1";

/// Home networks only: VPN adapters with public ranges are skipped.
fn broadcast_addresses() -> HashSet<Ipv4Addr> {
    if_addrs::get_if_addrs().unwrap_or_default().iter()
        .filter_map(|i| match &i.addr { if_addrs::IfAddr::V4(a) => Some(a), _ => None })
        .filter(|a| a.ip.is_private() || a.ip.is_link_local())
        .map(|a| Ipv4Addr::from(u32::from(a.ip) | !u32::from(a.netmask)))
        .collect()
}

/// Calls out for the paired phone until dropped. Probe and answer are both signed with a key from
/// the QR secret, so the phone stays silent to strangers and nobody can answer in its place.
pub struct Discovery(Arc<AtomicBool>);

impl Discovery {
    pub fn start(secret: &Key, last_host: Option<Ipv4Addr>, found: impl Fn(SocketAddr) + Send + 'static) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let (flag, key) = (stop.clone(), derive(secret, &[], "discovery"));
        std::thread::spawn(move || while !flag.load(Ordering::Relaxed) {
            if search(&key, last_host, &flag, &found).is_err() {
                std::thread::sleep(Duration::from_secs(1)); // no network at the moment
            }
        });
        Self(stop)
    }
}
impl Drop for Discovery {
    fn drop(&mut self) { self.0.store(true, Ordering::Relaxed) }
}

fn search(key: &Key, last: Option<Ipv4Addr>, stop: &AtomicBool, found: &impl Fn(SocketAddr)) -> std::io::Result<()> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.set_broadcast(true)?;
    let nonce: [u8; 16] = random();
    let probe = [PROBE, &nonce, &mac(key, &[PROBE, &nonce])].concat();
    let mut targets = broadcast_addresses();
    targets.extend(last);
    for t in targets { let _ = socket.send_to(&probe, (t, DISCOVERY_PORT)); }

    let until = Instant::now() + Duration::from_secs(1);
    let mut buf = [0; 64];
    while !stop.load(Ordering::Relaxed) {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() { break }
        socket.set_read_timeout(Some(left.min(Duration::from_millis(200)).max(Duration::from_millis(1))))?;
        // Windows reports a closed port on an earlier target as an error here; keep listening.
        let Ok((38, from)) = socket.recv_from(&mut buf) else { continue };
        let port = &buf[4..6];
        if &buf[..4] == REPLY && mac_ok(key, &[REPLY, &nonce, port].concat(), &buf[6..38]) && !stop.load(Ordering::Relaxed) {
            found(SocketAddr::new(from.ip(), u16::from_be_bytes([port[0], port[1]])));
        }
    }
    Ok(())
}

/// Addresses a home network can have; anything else is refused.
pub fn is_local(ip: &IpAddr) -> bool {
    matches!(ip, IpAddr::V4(a) if a.is_private() || a.is_link_local() || a.is_loopback())
}
