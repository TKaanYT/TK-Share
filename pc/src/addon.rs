//! Adds PC control to the phone app through Android's own wireless install.
//! The owner opens it on the phone and types the phone's code here; it is switched off again at the end.
use std::net::{Ipv4Addr, SocketAddrV4};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};
use std::{io::Read, thread};

const APP: &str = "com.tkshare.app";
/// Seconds. adb also tries the address the phone announces; if that never answers, Windows gives up after 21.
const WAIT: u64 = 28;

#[derive(Clone)]
pub enum Step { Ready, Working(&'static str), Failed(String), Done }

/// Addresses for pairing and for the connection after it. A phone may announce several, not all reachable.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Doors { pub pair: Vec<SocketAddrV4>, pub connect: Vec<SocketAddrV4> }

/// The add-on's files, kept in a folder next to this program.
pub fn folder() -> Option<PathBuf> {
    let d = std::env::current_exe().ok()?.parent()?.join("Kontrol eklentisi");
    (d.join("adb.exe").is_file() && d.join("kontrol.apk").is_file()).then_some(d)
}

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(dir.join("adb.exe"));
    // Own port, so another adb on this PC is left alone. No console window.
    c.args(args).env("ANDROID_ADB_SERVER_PORT", "5147").creation_flags(0x0800_0000).stdin(Stdio::null());
    c
}
fn adb(dir: &Path, args: &[&str], limit: u64) -> String {
    let Ok(mut child) = command(dir, args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() else { return "adb.exe açılamadı".into() };
    let pipes: [Box<dyn Read + Send>; 2] = [Box::new(child.stdout.take().unwrap()), Box::new(child.stderr.take().unwrap())];
    let readers = pipes.map(|mut p| thread::spawn(move || { let mut b = vec![]; let _ = p.read_to_end(&mut b); String::from_utf8_lossy(&b).into_owned() }));
    let end = Instant::now() + Duration::from_secs(limit);
    while matches!(child.try_wait(), Ok(None)) {
        if Instant::now() > end { let _ = child.kill(); let _ = child.wait(); return "Telefon zamanında yanıt vermedi".into() }
        thread::sleep(Duration::from_millis(50));
    }
    readers.map(|r| r.join().unwrap_or_default()).concat().trim().to_string()
}
/// The server outlives this call, so it must not inherit a pipe that somebody waits on.
fn start(dir: &Path) { let _ = command(dir, &["start-server"]).stdout(Stdio::null()).stderr(Stdio::null()).status(); }
pub fn stop(dir: &Path) { let _ = command(dir, &["kill-server"]).stdout(Stdio::null()).stderr(Stdio::null()).status(); }

fn doors(list: &str, only: Option<Ipv4Addr>) -> Doors {
    let find = |kind: &str| {
        let mut all: Vec<_> = list.lines().filter(|l| l.contains(kind)).filter_map(|l| address(l.split_whitespace().last()?))
            .filter(|a| only.is_none_or(|ip| *a.ip() == ip)).collect();
        all.sort();
        all.dedup();
        all
    };
    Doors { pair: find("_adb-tls-pairing."), connect: find("_adb-tls-connect.") }
}
/// Checks "192.168.1.20:41234".
pub fn address(s: &str) -> Option<SocketAddrV4> { s.trim().parse().ok().filter(|a: &SocketAddrV4| a.port() > 0) }

/// Looks for the phone's pairing window until `closed`.
pub fn watch(dir: PathBuf, only: Option<Ipv4Addr>, closed: Arc<AtomicBool>, found: impl Fn(Doors) + Send + 'static) {
    thread::spawn(move || {
        start(&dir);
        let mut last = Doors::default();
        while !closed.load(Ordering::Relaxed) {
            let now = doors(&adb(&dir, &["mdns", "services"], 5), only);
            if now != last { last = now.clone(); found(now) }
            thread::sleep(Duration::from_millis(1500));
        }
    });
}

pub fn install(dir: PathBuf, at: Doors, code: String, report: impl Fn(Step) + Send + 'static) {
    thread::spawn(move || {
        let result = run(&dir, at, &code, &report);
        stop(&dir);
        report(match result { Ok(()) => Step::Done, Err(e) => Step::Failed(e) });
    });
}
fn run(dir: &Path, at: Doors, code: &str, report: &impl Fn(Step)) -> Result<(), String> {
    report(Step::Working("Telefonla eşleşiyor…"));
    start(dir);
    // The code is only proven, never sent, so asking at a wrong address gives nothing away.
    let Some(ip) = at.pair.iter().find(|a| adb(dir, &["pair", &a.to_string(), code], WAIT).contains("Successfully paired")).map(|a| *a.ip()) else {
        return Err("Eşleşmedi. Telefonda pencereyi kapatıp yeniden aç, yeni kodu yaz.".into());
    };
    report(Step::Working("Telefona bağlanılıyor…"));
    let end = Instant::now() + Duration::from_secs(12);
    let phone = 'found: loop {
        // Only at the address that just proved it knows the code.
        for a in at.connect.iter().copied().chain(doors(&adb(dir, &["mdns", "services"], 5), Some(ip)).connect).filter(|a| *a.ip() == ip) {
            let a = a.to_string();
            if adb(dir, &["connect", &a], WAIT).contains("connected to") { break 'found a }
        }
        if Instant::now() > end { return Err("Eşleşti ama bağlanılamadı. Kablosuz hata ayıklama sayfasının üstündeki adresi yaz ve yeni kodla tekrar dene.".into()) }
        thread::sleep(Duration::from_millis(700));
    };
    report(Step::Working("Kuruluyor. Telefonda bir soru çıkarsa onayla…"));
    let apk = dir.join("kontrol.apk");
    let r = adb(dir, &["-s", &phone, "install", "-r", &apk.to_string_lossy()], 180);
    if r.contains("Success") { allow(dir, &phone); adb(dir, &["-s", &phone, "shell", "am", "start", "-n", &format!("{APP}/.MainActivity")], 10); }
    // Closed whether or not it worked. The link drops at once, so there is no answer to check.
    adb(dir, &["-s", &phone, "shell", "settings", "put", "global", "adb_wifi_enabled", "0"], 5);
    if r.contains("Success") { Ok(()) } else { Err(format!("Telefon kurulumu kabul etmedi: {}", r.lines().last().unwrap_or("yanıt yok"))) }
}

const SERVICE: &str = "com.tkshare.app/com.tkshare.app.ControlService";

/// The code typed here was the owner's yes to control, so the permission is switched on too. Other apps' services stay.
fn allow(dir: &Path, phone: &str) {
    let shell = |args: &[&str]| adb(dir, &[&["-s", phone, "shell", "settings"], args].concat(), 10);
    let now = shell(&["get", "secure", "enabled_accessibility_services"]);
    if let Some(all) = with_ours(&now) {
        shell(&["put", "secure", "enabled_accessibility_services", &all]);
        shell(&["put", "secure", "accessibility_enabled", "1"]);
    }
}
/// None when the answer is not a list of services: better no permission than somebody else's lost.
fn with_ours(now: &str) -> Option<String> {
    let list: Vec<&str> = match now.trim() { "" | "null" => vec![], s => s.split(':').collect() };
    if list.iter().any(|s| !s.contains('/') || !s.chars().all(|c| c.is_ascii_alphanumeric() || "._/$".contains(c))) { return None }
    let short = |s: &&&str| **s != SERVICE && **s != "com.tkshare.app/.ControlService";
    Some(list.iter().filter(short).copied().chain([SERVICE]).collect::<Vec<_>>().join(":"))
}

#[cfg(test)]
mod tests {
    use super::*;
    const LIST: &str = "List of discovered mdns services\nadb-A\t_adb-tls-connect._tcp\t192.168.1.9:40001\nadb-B\t_adb-tls-connect._tcp\t192.168.1.20:37001\nadb-B\t_adb-tls-pairing._tcp\t192.168.1.20:41234\nadb-B\t_adb-tls-pairing._tcp\t192.168.1.20:41234\nadb-C\t_adb-tls-pairing._tcp\t10.0.2.16:35945\n";
    #[test]
    fn switching_control_on_keeps_other_services() {
        assert_eq!(with_ours("null").unwrap(), SERVICE);
        assert_eq!(with_ours("").unwrap(), SERVICE);
        assert_eq!(with_ours("a.b/.C:x.y/x.y.Z$W\r\n").unwrap(), format!("a.b/.C:x.y/x.y.Z$W:{SERVICE}"));
        assert_eq!(with_ours(&format!("{SERVICE}:a.b/.C")).unwrap(), format!("a.b/.C:{SERVICE}"));
        assert_eq!(with_ours("error: device offline"), None);
        assert_eq!(with_ours("a/b;reboot"), None);
    }
    #[test]
    fn reads_the_announcements() {
        let all = doors(LIST, None);
        assert_eq!(all.pair, [address("10.0.2.16:35945").unwrap(), address("192.168.1.20:41234").unwrap()]);
        // Once the phone is known, nobody else's address is used.
        let one = doors(LIST, Some(Ipv4Addr::new(192, 168, 1, 20)));
        assert_eq!(one, Doors { pair: vec![address("192.168.1.20:41234").unwrap()], connect: vec![address("192.168.1.20:37001").unwrap()] });
        assert_eq!(doors("List of discovered mdns services", None), Doors::default());
    }
}
