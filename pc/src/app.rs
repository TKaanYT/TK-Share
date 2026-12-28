//! The window: pairing, searching for the phone, and the live screen with mouse and keyboard.
use crate::addon::{self, Doors, Step};
use crate::paint::*;
use crate::store::{Phone, Store};
use crate::sound::Sound;
use crate::video::{Screen, fit};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};
use tkshare::{crypto::{Key, verify_code}, discovery::{Discovery, is_local}, pairing::Offer, protocol::*, session::*};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_CAPTION_COLOR, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Power::*;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Result, w};

const QR_LIFETIME: Duration = Duration::from_secs(5 * 60);
const WM_NOTE: u32 = WM_APP;
const WM_LAYOUT: u32 = WM_APP + 1;
const HEADER: f32 = 44.0;
const FOOTER: f32 = 58.0;
/// How long the bar stays after fullscreen opens or the mouse leaves it.
const PEEK: Duration = Duration::from_secs(3);

/// Things other threads report to the window.
enum Note { Found(u32, SocketAddr), Session(u32, Event), Screen(u32, Screen), Picture(u32, u32, u32), VideoFailed(u32, String), Doors(u32, Doors), Step(u32, Step) }

#[derive(Clone)]
struct Mailbox { hwnd: isize, notes: Arc<Mutex<VecDeque<Note>>> }
impl Mailbox {
    fn post(&self, n: Note) {
        self.notes.lock().unwrap().push_back(n);
        unsafe { let _ = PostMessageW(Some(HWND(self.hwnd as _)), WM_NOTE, WPARAM(0), LPARAM(0)); }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Field { Address, Code, PairAt, ConnectAt }
#[derive(Clone, Copy, PartialEq)]
enum Action { Mute, NewCode, AskForget, Forget, Keep, Help, Type(Field), Connect, Key(u8), Fullscreen, Setup, Install, CloseSetup }

/// What the phone says about touching it from here.
#[derive(Clone, Copy, PartialEq)]
enum Control { On, NotInstalled, NoPermission, Off }

struct Live { name: String, address: String, code: String, rtt: Option<Duration>, control: Option<Control>, picture: (u32, u32), /// The phone is ready to send its sound.
    sound: bool, asked: Instant }

/// The page that adds control to the phone app.
struct Setup {
    dir: PathBuf, step: Step, closed: Arc<AtomicBool>,
    /// Seen on the network.
    doors: Doors,
    /// Told by the phone itself over the encrypted connection; works where the router hides the announcement.
    told: Doors,
}

impl Setup {
    fn found(&self) -> Doors {
        let both = |a: &[SocketAddrV4], b: &[SocketAddrV4]| { let mut v = a.to_vec(); v.extend(b.iter().filter(|x| !a.contains(x))); v };
        Doors { pair: both(&self.told.pair, &self.doors.pair), connect: both(&self.told.connect, &self.doors.connect) }
    }
}

struct App {
    hwnd: HWND,
    stage: HWND,
    painter: Painter,
    mail: Mailbox,
    store: Store,
    log: Log,
    pc_fp: Key,
    pc_name: String,
    offer: Option<(Offer, Instant)>,
    round: u32,
    discovery: Option<Discovery>,
    session: Option<Session>,
    screen: Option<Screen>,
    live: Option<Live>,
    manual: bool,
    host: Option<Ipv4Addr>,
    notice: Option<String>,
    hits: Vec<(D2D_RECT_F, Action)>,
    hover: Option<Action>,
    /// The button the mouse went down on, and the one the keyboard is on.
    down: Option<Action>,
    focus: Option<Action>,
    ring: bool,
    help: bool,
    asking: bool,
    texts: [String; 4],
    scroll: f32,
    /// Bring the focused control into view at the next drawing.
    reveal: bool,
    tick: u32,
    setup: Option<Setup>,
    visit: u32,
    pressed: bool,
    last_move: Instant,
    half: Option<u16>,
    wide: Option<bool>,
    windowed: Option<(WINDOWPLACEMENT, i32)>,
    /// Fullscreen only: the bar is visible until this moment.
    peek: Option<Instant>,
}

/// "--log <file>": how evenly picture and sound arrive, once a second. Off otherwise.
#[derive(Clone)]
struct Log(Option<PathBuf>);
impl Log {
    fn add(&self, line: &str) {
        let Some(p) = &self.0 else { return };
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
            let _ = std::io::Write::write_all(&mut f, format!("{:.2} {line}\n", t.as_secs_f64()).as_bytes());
        }
    }
}

thread_local! { static APP: RefCell<Option<App>> = const { RefCell::new(None) }; }
/// Runs on the app unless it is busy: resizing from inside a handler calls back into the window.
fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

pub fn run() -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let args: Vec<String> = std::env::args().collect();
        let custom = args.iter().position(|a| a == "--data").and_then(|i| args.get(i + 1)).map(PathBuf::from);
        if custom.is_none() {
            // Held until the program ends, so a second start only brings this window forward.
            CreateMutexW(None, false, w!("Local\\TkShare"))?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                if let Ok(h) = FindWindowW(w!("TkShare"), None) {
                    if IsIconic(h).as_bool() { let _ = ShowWindow(h, SW_RESTORE); }
                    let _ = SetForegroundWindow(h);
                }
                return Ok(());
            }
        }
        let dir = custom.unwrap_or_else(|| PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("TkShare"));

        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let arrow = LoadCursorW(None, IDC_ARROW)?;
        let icon = LoadIconW(Some(instance), windows::core::PCWSTR(1 as _)).unwrap_or_default();
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(main_proc), hInstance: instance, hCursor: arrow,
            hIcon: icon, hIconSm: icon, lpszClassName: w!("TkShare"), ..Default::default()
        });
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(stage_proc), hInstance: instance, hCursor: arrow,
            hbrBackground: CreateSolidBrush(COLORREF(0x16110e)), lpszClassName: w!("TkShareScreen"), ..Default::default()
        });
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), w!("TkShare"), w!("TK Share"), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT, CW_USEDEFAULT, 460, 780, None, None, Some(instance), None)?;
        let stage = CreateWindowExW(WINDOW_EX_STYLE(0), w!("TkShareScreen"), None, WS_CHILD, 0, 0, 1, 1, Some(hwnd), None, Some(instance), None)?;
        let dark: windows::core::BOOL = true.into();
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, 4);
        // Windows 11: title bar in the colour of the page. Older versions ignore it.
        let bar = COLORREF((BG & 0xff) << 16 | BG & 0xff00 | BG >> 16);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &bar as *const _ as _, 4);
        let store = Store::open(dir)?;
        let mut app = App {
            hwnd, stage, painter: Painter::new()?, mail: Mailbox { hwnd: hwnd.0 as isize, notes: Default::default() },
            log: Log(args.iter().position(|a| a == "--log").and_then(|i| args.get(i + 1)).map(PathBuf::from)),
            pc_fp: store.identity.fingerprint(), pc_name: std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into()), store,
            offer: None, round: 0, discovery: None, session: None, screen: None, live: None, manual: false, host: None, notice: None,
            hits: vec![], hover: None, down: None, focus: None, ring: false, help: false, asking: false, texts: Default::default(), scroll: 0.0, reveal: false, tick: 0,
            setup: None, visit: 0, pressed: false, last_move: Instant::now(),
            half: None, wide: None, windowed: None, peek: None,
        };
        if app.store.phone.is_none() { app.new_offer() } else { app.search() }
        let k = app.scale();
        app.place_window((440.0 * k) as i32, (780.0 * k) as i32, true);
        APP.with(|a| *a.borrow_mut() = Some(app));
        SetTimer(Some(hwnd), 1, 500, None);
        let _ = ShowWindow(hwnd, SW_SHOW);

        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() { let _ = TranslateMessage(&m); DispatchMessageW(&m); }
        Ok(())
    }
}

impl App {
    fn scale(&self) -> f32 { unsafe { GetDpiForWindow(self.hwnd) as f32 / 96.0 } }
    fn client(&self) -> (i32, i32) {
        let mut r = RECT::default();
        unsafe { let _ = GetClientRect(self.hwnd, &mut r); }
        (r.right, r.bottom)
    }
    /// The phone's screen is what the window shows, so mouse and keyboard belong to it.
    fn mirroring(&self) -> bool { self.live.is_some() && self.setup.is_none() }
    fn refresh(&self) { unsafe { let _ = InvalidateRect(Some(self.hwnd), None, false); } }

    // --- pairing and connecting ---

    fn new_offer(&mut self) { self.offer = Some((Offer::new(&self.pc_fp, &self.pc_name), Instant::now())); self.search(); }

    fn search(&mut self) {
        self.round += 1;
        let (round, mail) = (self.round, self.mail.clone());
        let (secret, host) = match (&self.offer, &self.store.phone) {
            (Some((o, _)), _) => (o.secret, None),
            (None, Some(p)) => (p.secret, p.host),
            (None, None) => return,
        };
        self.discovery = Some(Discovery::start(&secret, host, move |a| mail.post(Note::Found(round, a))));
        self.refresh();
    }

    fn connect(&mut self, address: SocketAddr, manual: bool) {
        if self.session.is_some() || !is_local(&address.ip()) { return }
        self.manual = manual;
        self.host = match address.ip() { IpAddr::V4(a) => Some(a), _ => None };
        let (secret, phone_fp) = match (&self.offer, &self.store.phone) {
            (Some((o, _)), _) => (o.secret, None),
            (None, Some(p)) => (p.secret, Some(p.fp)),
            (None, None) => return,
        };
        let (round, mail) = (self.round, self.mail.clone());
        // Video skips the window thread, so a busy interface never delays the picture.
        let line: Mutex<Option<(Session, Screen)>> = Default::default();
        let stage = self.stage.0 as isize;
        let held: Arc<Mutex<Option<Session>>> = Default::default();
        let own = held.clone();
        // Made with the first sound, so a silent phone costs nothing.
        let sound: Mutex<Option<Sound>> = Default::default();
        let log = self.log.clone();
        let session = Session::connect(Config { address, identity: self.store.identity.clone(), secret, phone_fp, name: self.pc_name.clone() }, move |e| {
            let play = |f: &dyn Fn(&Sound)| {
                let log = log.clone();
                f(sound.lock().unwrap().get_or_insert_with(|| Sound::start(move |held, gaps, loud| log.add(&format!("sound reserve {:.0} ms, gaps {gaps}, loudest {loud:.3}", held * 1000.0)))));
            };
            let e = match e {
                Event::Message(SOUND_CONFIG, b) => return play(&|s| s.config(b.clone())),
                Event::Message(SOUND_FRAME, b) => return play(&|s| s.frame(b.clone())),
                e => e,
            };
            let mut line = line.lock().unwrap();
            match e {
                Event::Ready { .. } => {
                    let s = own.lock().unwrap().clone().unwrap();
                    let (key, bad, log) = (s.clone(), mail.clone(), log.clone());
                    let screen = Screen::start(HWND(stage as _), move || key.send(KEYFRAME, &[]),
                        move |n, gap| log.add(&format!("picture {n} shown, longest gap {} ms", gap.as_millis())), move |m| bad.post(Note::VideoFailed(round, m)));
                    mail.post(Note::Screen(round, screen.clone()));
                    *line = Some((s, screen));
                }
                Event::Message(VIDEO_FRAME, b) => {
                    if let Some((s, v)) = &*line && !v.frame(b) { s.send(KEYFRAME, &[]) }
                    return;
                }
                Event::Message(VIDEO_CONFIG, b) if b.len() > 4 => {
                    let size = |i| u16::from_be_bytes([b[i], b[i + 1]]) as u32;
                    mail.post(Note::Picture(round, size(0), size(2)));
                    if let Some((_, v)) = &*line { v.config(b) }
                    return;
                }
                Event::End(_) => *line = None,
                _ => {}
            }
            mail.post(Note::Session(round, e));
        });
        *held.lock().unwrap() = Some(session.clone());
        self.session = Some(session);
    }

    fn note(&mut self, n: Note) {
        match n {
            Note::Found(r, a) if r == self.round => self.connect(a, false),
            Note::Screen(r, s) if r == self.round => self.screen = Some(s),
            Note::Session(r, e) if r == self.round => self.event(e),
            Note::Picture(r, w, h) if r == self.round => {
                if let Some(l) = &mut self.live { l.picture = (w, h) }
                if self.setup.is_none() { self.shape(w, h) }
            }
            Note::VideoFailed(r, m) if r == self.round => {
                self.leave(Some(format!("Görüntü bu bilgisayarda açılamadı: {m}")));
                self.search();
            }
            Note::Doors(v, d) if v == self.visit => {
                if let Some(s) = &mut self.setup { s.doors = d }
                self.install_when_ready();
                self.refresh();
            }
            Note::Step(v, step) if v == self.visit => {
                if matches!(step, Step::Failed(_)) { self.texts[Field::Code as usize].clear(); self.focus = Some(Action::Type(Field::Code)); self.watch() }
                if let Some(s) = &mut self.setup { s.step = step }
                self.refresh();
            }
            _ => {}
        }
    }

    fn event(&mut self, e: Event) {
        match e {
            Event::Ready { name, fp } => {
                self.discovery = None;
                self.notice = None;
                let host = self.host;
                let secret = self.offer.take().map(|(o, _)| o.secret).or(self.store.phone.as_ref().map(|p| p.secret)).unwrap();
                let (muted, declined) = self.store.phone.as_ref().map_or((false, false), |p| (p.muted, p.declined && p.fp == fp));
                // Control is in and the phone is back: show its screen.
                if self.setup.as_ref().is_some_and(|s| matches!(s.step, Step::Done)) { self.close_setup() }
                self.store.phone = Some(Phone { name: name.clone(), host, fp, secret, muted, declined });
                if let Err(e) = self.store.save() { self.notice = Some(e.message()) }
                self.live = Some(Live {
                    name, address: host.map(|h| h.to_string()).unwrap_or_default(), code: verify_code(&self.pc_fp, &fp),
                    rtt: None, control: None, picture: (9, 16), sound: false, asked: Instant::now(),
                });
                unsafe {
                    SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED);
                    if self.setup.is_none() { let _ = ShowWindow(self.stage, SW_SHOWNA); }
                }
                if self.setup.is_some() && let Some(s) = &self.session { s.send(SETUP, &[1]) }
                self.focus = None;
                self.layout();
            }
            Event::Message(STATUS, b) => {
                let state = match (b.first(), b.get(1)) {
                    (Some(1), _) => Control::On, (_, Some(0)) => Control::NotInstalled, (_, Some(2)) => Control::Off, _ => Control::NoPermission,
                };
                if let Some(l) = &mut self.live { l.control = Some(state); l.sound = b.get(2) == Some(&1) }
                self.ask_sound();
                // A phone without control gets it on the way in; saying no once is enough.
                if state == Control::NotInstalled && self.setup.is_none() && self.store.phone.as_ref().is_some_and(|p| !p.declined) { self.open_setup() }
                if state == Control::On { self.decline(false) }
                self.refresh();
            }
            Event::Message(DOORS, b) if b.len() >= 4 => {
                let at = |i| {
                    let port = u16::from_be_bytes([b[i], b[i + 1]]);
                    self.host.filter(|_| port > 0).map(|h| SocketAddrV4::new(h, port)).into_iter().collect::<Vec<_>>()
                };
                let told = Doors { pair: at(0), connect: at(2) };
                if let Some(s) = &mut self.setup { s.told = told }
                self.install_when_ready();
                self.refresh();
            }
            Event::Message(..) => {}
            Event::Rtt(d) => if let Some(l) = &mut self.live {
                // Measured ten times a second; the number shown moves calmly.
                l.rtt = Some(l.rtt.map_or(d, |r| (r * 9 + d) / 10));
                if l.asked.elapsed() > Duration::from_secs(1) {
                    l.asked = Instant::now();
                    self.log.add(&format!("round trip {} ms", l.rtt.unwrap_or_default().as_millis()));
                    self.refresh()
                }
            },
            Event::End(end) => {
                let was_live = self.live.is_some();
                let notice = match end {
                    // Installing restarts the phone app; that is no news.
                    End::Bye | End::Failed(_) if self.setup.is_some() => None,
                    End::WrongPhone => Some("Ağdaki başka bir cihaz telefonunun yerine geçmeye çalıştı ve engellendi."),
                    End::Bye => Some("Telefon paylaşımı durdurdu."),
                    End::Failed(_) if was_live => Some("Bağlantı koptu. Telefon görününce kendiliğinden bağlanacak."),
                    End::Failed(_) if self.manual => Some("Bu adresteki telefona bağlanılamadı. Adresi ve telefonda paylaşımın açık olduğunu kontrol et."),
                    End::Failed(_) => None,
                };
                let notice = notice.map(Into::into).or(self.notice.take());
                self.leave(notice);
                self.search();
            }
        }
    }

    fn muted(&self) -> bool { self.store.phone.as_ref().is_some_and(|p| p.muted) }
    /// Muted here means not sent at all, which spares the Wi-Fi.
    fn ask_sound(&self) {
        if self.live.as_ref().is_some_and(|l| l.sound) && let Some(s) = &self.session { s.send(SOUND, &[!self.muted() as u8]) }
    }

    /// Back to the start screen, everything about the connection released.
    fn leave(&mut self, notice: Option<String>) {
        if let Some(s) = self.session.take() { s.close() }
        self.screen = None;
        self.notice = notice;
        self.pressed = false;
        if self.live.take().is_some() {
            if self.windowed.is_some() { self.fullscreen() }
            // The window keeps its place and size: the phone is often back within seconds.
            unsafe {
                SetThreadExecutionState(ES_CONTINUOUS);
                let _ = ShowWindow(self.stage, SW_HIDE);
            }
            self.scroll = 0.0;
        }
        self.refresh();
    }

    fn act(&mut self, a: Action) {
        match a {
            Action::Mute => {
                if let Some(p) = &mut self.store.phone { p.muted = !p.muted }
                let _ = self.store.save();
                self.ask_sound();
            }
            Action::NewCode => { self.notice = None; self.new_offer() }
            Action::Help => { self.help = !self.help; self.focus = self.help.then_some(Action::Type(Field::Address)); self.reveal = true }
            Action::Type(_) => self.focus = Some(a),
            Action::Connect => {
                let t = self.texts[Field::Address as usize].clone();
                let a = t.parse::<SocketAddr>().ok().or(t.parse::<IpAddr>().ok().map(|i| SocketAddr::new(i, PORT)));
                match a {
                    Some(a) if is_local(&a.ip()) => { self.notice = Some("Bağlanılıyor…".into()); self.connect(a, true) }
                    _ => self.notice = Some("Bu bir ev ağı adresi değil. Örnek: 192.168.1.20".into()),
                }
            }
            Action::Key(k) => self.key(k),
            Action::Fullscreen => self.fullscreen(),
            Action::AskForget => self.asking = true,
            Action::Keep => self.asking = false,
            Action::Forget => self.forget(),
            Action::Setup => self.open_setup(),
            Action::Install => self.install(),
            Action::CloseSetup => {
                if self.setup.as_ref().is_some_and(|s| matches!(s.step, Step::Ready | Step::Failed(_))) { self.decline(true) }
                self.close_setup()
            }
        }
        self.refresh();
    }

    // --- adding control to the phone app ---

    fn decline(&mut self, no: bool) {
        if let Some(p) = self.store.phone.as_mut().filter(|p| p.declined != no) { p.declined = no; let _ = self.store.save(); }
    }
    /// The code is complete and the phone found: nothing left to press.
    fn install_when_ready(&mut self) {
        let Some(s) = &self.setup else { return };
        if self.texts[Field::Code as usize].len() == 6 && !matches!(s.step, Step::Working(_) | Step::Done) && !s.found().pair.is_empty() { self.install() }
    }
    fn open_setup(&mut self) {
        let Some(dir) = addon::folder() else { return };
        if self.windowed.is_some() { self.fullscreen() }
        self.setup = Some(Setup { dir, step: Step::Ready, doors: Doors::default(), told: Doors::default(), closed: Default::default() });
        if let Some(s) = &self.session { s.send(SETUP, &[1]) }
        for f in [Field::Code, Field::PairAt, Field::ConnectAt] { self.texts[f as usize].clear() }
        self.focus = Some(Action::Type(Field::Code));
        self.scroll = 0.0;
        unsafe { let _ = ShowWindow(self.stage, SW_HIDE); }
        self.watch();
    }
    fn watch(&mut self) {
        self.visit += 1;
        let (visit, mail) = (self.visit, self.mail.clone());
        let only = if self.live.is_some() { self.host.filter(|h| !h.is_loopback()) } else { None };
        let Some(s) = &mut self.setup else { return };
        s.closed = Default::default();
        s.doors = Doors::default();
        addon::watch(s.dir.clone(), only, s.closed.clone(), move |d| mail.post(Note::Doors(visit, d)));
    }
    /// The addresses to use: found on the network, else typed in.
    fn doors(&self) -> Doors {
        let Some(s) = &self.setup else { return Doors::default() };
        let mut d = s.found();
        if d.pair.is_empty() { d.pair.extend(addon::address(&self.texts[Field::PairAt as usize])) }
        // The second address differs only in its port, so the port alone is enough.
        let second = &self.texts[Field::ConnectAt as usize];
        let port = second.parse::<u16>().ok().filter(|p| *p > 0);
        d.connect.extend(addon::address(second).or(d.pair.first().zip(port).map(|(a, p)| SocketAddrV4::new(*a.ip(), p))));
        d
    }
    fn install(&mut self) {
        let (code, doors) = (self.texts[Field::Code as usize].clone(), self.doors());
        let Some(s) = &mut self.setup else { return };
        if matches!(s.step, Step::Working(_)) { return }
        if code.len() != 6 { s.step = Step::Failed("Telefondaki 6 haneli kodu yaz.".into()); return }
        if doors.pair.is_empty() { s.step = Step::Failed("Telefonda çıkan pencere bulunamadı. Kodun altındaki adresi de yaz.".into()); return }
        s.closed.store(true, Ordering::Relaxed);
        s.step = Step::Working("Başlıyor…");
        self.focus = None;
        let (visit, mail) = (self.visit, self.mail.clone());
        addon::install(s.dir.clone(), doors, code, move |st| mail.post(Note::Step(visit, st)));
    }
    fn close_setup(&mut self) {
        if self.setup.as_ref().is_some_and(|s| matches!(s.step, Step::Working(_))) { return }
        let Some(s) = self.setup.take() else { return };
        s.closed.store(true, Ordering::Relaxed);
        if let Some(s) = &self.session { s.send(SETUP, &[0]) }
        self.visit += 1;
        std::thread::spawn(move || addon::stop(&s.dir));
        self.focus = None;
        self.scroll = 0.0;
        if let Some(l) = &self.live {
            let (w, h) = l.picture;
            unsafe { let _ = ShowWindow(self.stage, SW_SHOWNA); }
            self.shape(w, h);
        }
    }

    fn forget(&mut self) {
        self.asking = false;
        self.leave(None);
        self.store.phone = None;
        if let Err(e) = self.store.save() { self.notice = Some(e.message()) }
        self.new_offer();
    }

    // --- to the phone ---

    fn control(&self) -> Option<&Session> { self.live.as_ref().filter(|l| l.control == Some(Control::On)).and(self.session.as_ref()) }
    fn key(&self, code: u8) { if let Some(s) = self.control() { s.send(KEY, &[code]) } }
    fn text(&self, t: &str) {
        let t = t.replace("\r\n", "\n");
        let end = (0..=t.len().min(16_000)).rev().find(|i| t.is_char_boundary(*i)).unwrap_or(0);
        if let Some(s) = self.control() && end > 0 { s.send(TEXT, &t.as_bytes()[..end]) }
    }

    /// Position on the phone as 0..65535, or nothing outside the picture.
    fn place(&self, x: i32, y: i32, clamp: bool) -> Option<[u8; 4]> {
        let l = self.live.as_ref()?;
        let mut r = RECT::default();
        unsafe { GetClientRect(self.stage, &mut r).ok()? }
        let (px, py, w, h) = fit(l.picture.0, l.picture.1, r.right, r.bottom);
        let (u, v) = ((x - px) as f32 / w as f32, (y - py) as f32 / h as f32);
        if !clamp && !((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)) { return None }
        let n = |f: f32| ((f.clamp(0.0, 1.0) * 65535.0) as u16).to_be_bytes();
        let ([a, b], [c, d]) = (n(u), n(v));
        Some([a, b, c, d])
    }
    fn touch(&self, action: u8, at: [u8; 4]) {
        if let Some(s) = self.control() { s.send(TOUCH, &[action, at[0], at[1], at[2], at[3]]) }
    }
    fn wheel(&self, screen: POINT, delta: i16, sideways: bool) {
        let mut p = screen;
        unsafe { let _ = ScreenToClient(self.stage, &mut p); }
        let (Some(s), Some(at)) = (self.control(), self.place(p.x, p.y, false)) else { return };
        let step = ((delta as f32 * 1.2) as i16).clamp(-600, 600);
        let (dx, dy) = if sideways { (-step, 0) } else { (0, step) };
        s.send(SCROLL, &[&at[..], &dx.to_be_bytes(), &dy.to_be_bytes()].concat());
    }

    fn stage_mouse(&mut self, msg: u32, x: i32, y: i32) {
        if msg == WM_MOUSEMOVE && self.windowed.is_some() && self.peek.is_none() && !self.pressed && y >= self.client().1 - 3 {
            self.peek = Some(Instant::now() + PEEK);
            self.layout();
        }
        match msg {
            WM_LBUTTONDOWN => if self.control().is_some() && let Some(p) = self.place(x, y, false) {
                self.pressed = true;
                unsafe { SetCapture(self.stage); }
                self.touch(0, p);
            },
            WM_MOUSEMOVE if self.pressed && self.last_move.elapsed() >= Duration::from_millis(7) => {
                self.last_move = Instant::now();
                if let Some(p) = self.place(x, y, true) { self.touch(1, p) }
            }
            WM_LBUTTONUP | WM_CAPTURECHANGED if self.pressed => {
                self.pressed = false;
                if msg == WM_LBUTTONUP { unsafe { let _ = ReleaseCapture(); } }
                if let Some(p) = self.place(x, y, true) { self.touch(2, p) }
            }
            WM_RBUTTONDOWN => self.key(1),
            WM_MBUTTONDOWN => self.key(2),
            _ => {}
        }
    }

    fn key_down(&mut self, vk: VIRTUAL_KEY) -> bool {
        if !self.mirroring() { return self.page_key(vk) }
        if vk == VK_F11 { self.fullscreen(); return true }
        let code = match vk {
            VK_ESCAPE => 1, VK_RETURN => 6, VK_BACK => 7, VK_DELETE => 8, VK_LEFT => 9, VK_RIGHT => 10, VK_UP => 11, VK_DOWN => 12, VK_TAB => 13,
            _ => return false,
        };
        self.key(code);
        true
    }
    /// Keyboard on our own pages: Tab moves, Enter or Space presses, Esc goes back.
    fn page_key(&mut self, vk: VIRTUAL_KEY) -> bool {
        match vk {
            VK_TAB => {
                let n = self.hits.len();
                if n == 0 { return true }
                let back = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                let now = self.hits.iter().position(|(_, a)| Some(*a) == self.focus);
                let next = match now { Some(i) => (i + if back { n - 1 } else { 1 }) % n, None if back => n - 1, None => 0 };
                self.focus = Some(self.hits[next].1);
                self.ring = true;
                self.reveal = true;
            }
            VK_RETURN => match self.focus {
                Some(Action::Type(Field::Address)) => self.act(Action::Connect),
                Some(Action::Type(_)) => self.act(Action::Install),
                Some(a) => self.act(a),
                None => return false,
            },
            VK_SPACE => match self.focus { Some(Action::Type(_)) | None => return false, Some(a) => self.act(a) },
            VK_ESCAPE => if self.asking { self.asking = false } else if self.setup.is_some() { self.act(Action::CloseSetup) },
            _ => return false,
        }
        self.refresh();
        true
    }
    fn char(&mut self, unit: u16) {
        if !self.mirroring() {
            let Some(Action::Type(f)) = self.focus else { return };
            self.reveal = true;
            let fits = |c: &char| c.is_ascii_digit() || f != Field::Code && ".:".contains(*c);
            let t = &mut self.texts[f as usize];
            match unit {
                0x08 => { t.pop(); }
                0x16 => t.extend(clipboard(self.hwnd).chars().filter(fits)),
                _ => t.extend(char::from_u32(unit as u32).filter(fits)),
            }
            t.truncate(if f == Field::Code { 6 } else { 21 });
            if f == Field::Code { self.install_when_ready() }
            return self.refresh();
        }
        match unit {
            0x16 => self.text(&clipboard(self.hwnd)),
            0xd800..=0xdbff => self.half = Some(unit),
            0..=31 | 127 => {}
            _ => {
                let units: Vec<u16> = self.half.take().into_iter().chain([unit]).collect();
                if let Ok(t) = String::from_utf16(&units) { self.text(&t) }
            }
        }
    }

    // --- window size ---

    /// Sizes the window around its present centre, or the screen's.
    fn place_window(&self, w: i32, h: i32, centre: bool) {
        unsafe {
            let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST), &mut m);
            let (mut o, mut c) = (RECT::default(), RECT::default());
            let _ = (GetWindowRect(self.hwnd, &mut o), GetClientRect(self.hwnd, &mut c));
            let (w, h) = (w + (o.right - o.left - c.right), h + (o.bottom - o.top - c.bottom));
            let a = m.rcWork;
            let (w, h) = (w.min(a.right - a.left), h.min(a.bottom - a.top));
            let r = if centre { a } else { o };
            let x = ((r.left + r.right - w) / 2).clamp(a.left, a.right - w);
            let y = ((r.top + r.bottom - h) / 2).clamp(a.top, a.bottom - h);
            let _ = SetWindowPos(self.hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
    /// While the owner drags an edge, the window follows the phone's shape, so no black bars appear.
    fn keep_shape(&self, edge: u32, r: &mut RECT) {
        let Some(l) = self.live.as_ref().filter(|_| self.mirroring() && self.windowed.is_none()) else { return };
        let (mut o, mut c) = (RECT::default(), RECT::default());
        unsafe { let _ = (GetWindowRect(self.hwnd, &mut o), GetClientRect(self.hwnd, &mut c)); }
        let (fw, fh) = (o.right - o.left - c.right, o.bottom - o.top - c.bottom + self.bars().round() as i32);
        let ratio = l.picture.0 as f32 / l.picture.1 as f32;
        if edge == WMSZ_LEFT || edge == WMSZ_RIGHT {
            // Never taller than the screen; beyond that only the width grows.
            let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            unsafe { let _ = GetMonitorInfoW(MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST), &mut m); }
            let most = (m.rcWork.bottom - r.top).max(o.bottom - o.top);
            r.bottom = r.top + (fh + ((r.right - r.left - fw) as f32 / ratio).round() as i32).min(most);
        } else {
            let w = (fw + ((r.bottom - r.top - fh) as f32 * ratio).round() as i32).max(fw + (400.0 * self.scale()) as i32);
            if edge == WMSZ_TOPLEFT || edge == WMSZ_BOTTOMLEFT { r.left = r.right - w } else { r.right = r.left + w }
        }
    }
    /// Shapes the window like the phone, once per orientation.
    fn shape(&mut self, w: u32, h: u32) {
        let wide = w > h;
        if self.wide.replace(wide) == Some(wide) || self.windowed.is_some() || unsafe { IsZoomed(self.hwnd).as_bool() } { return self.layout() }
        unsafe {
            let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST), &mut m);
            let (aw, ah) = ((m.rcWork.right - m.rcWork.left) as f32, (m.rcWork.bottom - m.rcWork.top) as f32);
            let bars = self.bars();
            let k = ((ah * 0.9 - bars) / h as f32).min(aw * 0.8 / w as f32);
            self.place_window((w as f32 * k).round().max(400.0 * self.scale()) as i32, (h as f32 * k + bars).round() as i32, false);
        }
        self.layout();
    }
    fn bars(&self) -> f32 {
        let bars = match self.windowed { None => HEADER + FOOTER, Some(_) if self.peek.is_some() => FOOTER, _ => 0.0 };
        bars * self.scale()
    }
    fn layout(&self) {
        let (w, h) = self.client();
        if self.live.is_some() {
            let top = if self.windowed.is_some() { 0 } else { (HEADER * self.scale()).round() as i32 };
            unsafe { let _ = MoveWindow(self.stage, 0, top, w, (h - self.bars().round() as i32).max(1), true); }
            if let Some(s) = &self.screen { s.redraw() }
        }
        self.refresh();
    }
    fn fullscreen(&mut self) {
        unsafe {
            if let Some((p, style)) = self.windowed.take() {
                SetWindowLongW(self.hwnd, GWL_STYLE, style);
                let _ = SetWindowPlacement(self.hwnd, &p);
                let _ = SetWindowPos(self.hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
            } else {
                let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                let _ = GetWindowPlacement(self.hwnd, &mut p);
                let style = GetWindowLongW(self.hwnd, GWL_STYLE);
                self.windowed = Some((p, style));
                // Shown at first, so the way back out is seen once.
                self.peek = Some(Instant::now() + PEEK);
                let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                let _ = GetMonitorInfoW(MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST), &mut m);
                SetWindowLongW(self.hwnd, GWL_STYLE, style & !(WS_OVERLAPPEDWINDOW.0 as i32));
                let r = m.rcMonitor;
                let _ = SetWindowPos(self.hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_FRAMECHANGED);
            }
        }
        self.layout();
    }

    /// Twice a second: what changes with time alone.
    fn beat(&mut self) {
        self.tick += 1;
        if self.session.is_none() && self.offer.as_ref().is_some_and(|o| o.1.elapsed() > QR_LIFETIME) { self.new_offer() }
        if self.windowed.is_some() && let Some(end) = self.peek {
            if self.hover.is_some() { self.peek = Some(Instant::now() + PEEK) }
            else if Instant::now() > end { self.peek = None; self.layout() }
        }
        if !self.mirroring() { self.refresh() }
    }

    // --- drawing ---

    fn paint(&mut self) {
        let k = self.scale();
        let (w, h) = self.client();
        if w == 0 || h == 0 || self.painter.begin(self.hwnd, (w as u32, h as u32), 96.0 * k).is_err() { return }
        self.hits.clear();
        let (w, h) = (w as f32 / k, h as f32 / k);
        if self.mirroring() { self.paint_live(w, h) } else {
            // Drawn once to learn its height, then again in the middle of the window.
            let used = self.page(w, 0.0);
            let extra = (used + 48.0 - h).max(0.0);
            let top = ((h - used) * 0.42).max(24.0);
            if std::mem::take(&mut self.reveal) && let Some((r, _)) = self.hits.iter().find(|(_, a)| Some(*a) == self.focus) {
                let (above, below) = (r.top + top - 24.0, r.bottom + top + 24.0 - h);
                self.scroll = self.scroll.clamp(below.min(above), above);
            }
            self.scroll = self.scroll.clamp(0.0, extra);
            self.painter.clear();
            self.hits.clear();
            self.page(w, top - self.scroll);
            if extra > 0.0 {
                let track = h - 8.0;
                let thumb = track * h / (h + extra);
                self.painter.fill(rect(w - 7.0, 4.0 + (track - thumb) * self.scroll / extra, 4.0, thumb), 2.0, EDGE);
            }
        }
        self.painter.end();
    }

    fn page(&mut self, w: f32, top: f32) -> f32 {
        if self.setup.is_some() { return self.page_setup(w, top) }
        if self.offer.is_some() { self.page_pair(w, top) } else { self.page_wait(w, top) }
    }

    fn target(&mut self, r: D2D_RECT_F, radius: f32, a: Action) {
        if self.ring && self.focus == Some(a) {
            self.painter.outline(D2D_RECT_F { left: r.left - 3.0, top: r.top - 3.0, right: r.right + 3.0, bottom: r.bottom + 3.0 }, radius + 3.0, BLUE);
        }
        self.hits.push((r, a));
    }
    /// A button as wide as its words. Returns its right edge.
    fn button(&mut self, x: f32, y: f32, label: &str, a: Action, ink: u32) -> f32 {
        let r = rect(x, y, self.painter.measure(label, Font::Body, 1000.0).0 + 36.0, 40.0);
        let (hot, held) = (self.hover == Some(a), self.down == Some(a));
        let main = ink == INK;
        let fill = match (main, hot, held) { (true, _, true) => 0x5f9bef, (true, true, _) => 0x9cc5ff, (true, ..) => BLUE, (_, _, true) => EDGE, (_, true, _) => HOVER, _ => PANEL };
        self.painter.fill(r, 10.0, fill);
        self.painter.centered(label, Font::Body, ink, r);
        self.target(r, 10.0, a);
        r.right
    }
    fn link(&mut self, x: f32, y: f32, label: &str, a: Action, ink: u32) -> f32 {
        let (w, h) = self.painter.measure(label, Font::Small, 1000.0);
        self.painter.text(label, Font::Small, if self.hover == Some(a) { LIGHT } else { ink }, x, y, w + 2.0);
        self.target(rect(x - 6.0, y - 6.0, w + 12.0, h + 12.0), 6.0, a);
        x + w
    }
    fn field(&mut self, r: D2D_RECT_F, f: Field, hint: &str) {
        let a = Action::Type(f);
        let on = self.focus == Some(a);
        let shown = self.texts[f as usize].clone();
        self.painter.fill(r, 10.0, PANEL);
        self.painter.outline(r, 10.0, if on { BLUE } else { EDGE });
        let (x, y) = (r.left + 13.0, r.top + 10.0);
        if shown.is_empty() { self.painter.line(hint, Font::Body, 0x667180, x, y, r.right - x - 8.0); }
        else { self.painter.line(&shown, Font::Body, LIGHT, x, y, r.right - x - 8.0); }
        if on && self.tick % 2 == 0 {
            let w = if shown.is_empty() { -4.0 } else { self.painter.measure(&shown, Font::Body, 1000.0).0 };
            self.painter.fill(rect((x + w + 1.0).min(r.right - 6.0), y, 1.5, 20.0), 0.0, BLUE);
        }
        self.hits.push((r, a));
    }
    fn steps(&self, lines: &[&str], x: f32, mut y: f32, width: f32) -> f32 {
        for (n, line) in lines.iter().enumerate() {
            let badge = rect(x, y - 1.0, 24.0, 24.0);
            self.painter.fill(badge, 12.0, HOVER);
            self.painter.centered(&(n + 1).to_string(), Font::Small, LIGHT, badge);
            y += self.painter.text(line, Font::Body, LIGHT, x + 36.0, y, width - 36.0).max(24.0) + 10.0;
        }
        y
    }
    fn banner(&self, s: &str, ink: u32, x: f32, y: f32, width: f32) -> f32 {
        let (_, h) = self.painter.measure(s, Font::Body, width - 28.0);
        self.painter.fill(rect(x, y, width, h + 22.0), 10.0, PANEL);
        self.painter.text(s, Font::Body, ink, x + 14.0, y + 11.0, width - 28.0);
        y + h + 22.0
    }

    fn page_pair(&mut self, w: f32, top: f32) -> f32 {
        let Some((text, age)) = self.offer.as_ref().map(|(o, t)| (o.text.clone(), t.elapsed())) else { return top };
        // Side by side when the window is wide, one under the other when it is not.
        let wide = w >= 760.0;
        let side = if wide { 340.0 } else { (w - 48.0).min(290.0) };
        let width = if wide { 360.0 } else { (w - 48.0).min(400.0) };
        let x = if wide { (w - side - 48.0 - width) / 2.0 + side + 48.0 } else { (w - width) / 2.0 };
        let mut y = top;
        if wide { self.painter.qr(rect(x - 48.0 - side, top, side, side), &text) }
        y += self.painter.text("Telefonunu eşleştir", Font::Title, LIGHT, x, y, width) + 18.0;
        if !wide {
            self.painter.qr(rect((w - side) / 2.0, y, side, side), &text);
            y += side + 22.0;
        }
        y = self.steps(&["Telefon ve bilgisayar aynı Wi-Fi ağında olsun.", "Telefonda TK Share'i aç, \"QR kodu tara\"ya dokun.",
            "Paylaşımı onayla. Ekran burada açılır."], x, y, width) + 4.0;
        let left = QR_LIFETIME.saturating_sub(age).as_secs();
        let line = format!("Kod {}:{:02} sonra yenilenir.", left / 60, left % 60);
        self.painter.text(&line, Font::Small, QUIET, x, y, width);
        self.link(x + self.painter.measure("Kod 0:00 sonra yenilenir.", Font::Small, 400.0).0 + 10.0, y, "Şimdi yenile", Action::NewCode, BLUE);
        y += 24.0;
        y += self.painter.text("Kodun fotoğrafını kimseyle paylaşma.", Font::Small, QUIET, x, y, width) + 18.0;
        y = self.trouble(x, y, width);
        if wide { y.max(top + side) } else { y }
    }

    fn page_wait(&mut self, w: f32, top: f32) -> f32 {
        let Some(name) = self.store.phone.as_ref().map(|p| p.name.clone()) else { return top };
        let width = (w - 48.0).min(400.0);
        let x = (w - width) / 2.0;
        let mut y = top;
        for i in 0..3 { self.painter.dot(x + 5.0 + i as f32 * 14.0, y + 10.0, 4.0, if self.tick % 3 == i { AMBER } else { EDGE }) }
        self.painter.text("Telefon aranıyor", Font::Body, AMBER, x + 48.0, y, width);
        y += 30.0;
        self.painter.line(&name, Font::Title, LIGHT, x, y, width);
        y += 50.0;
        y = self.steps(&["Telefonda TK Share'i aç.", "\"Paylaşımı başlat\"a dokun ve onayla.", "Ekran burada kendiliğinden açılır."], x, y, width) + 10.0;
        y = self.trouble(x, y, width) + 18.0;
        self.painter.fill(rect(x, y, width, 1.0), 0.0, HOVER);
        y += 18.0;
        if self.asking {
            y += self.painter.text("Telefon unutulsun mu? Yeniden bağlanmak için QR kodu tekrar taraman gerekir.", Font::Body, LIGHT, x, y, width) + 14.0;
            let next = self.button(x, y, "Evet, unut", Action::Forget, RED) + 10.0;
            self.button(next, y, "Vazgeç", Action::Keep, LIGHT);
            return y + 40.0;
        }
        let end = x + self.painter.text_width("Yalnızca bu telefon bağlanabilir.");
        self.painter.text("Yalnızca bu telefon bağlanabilir.", Font::Small, QUIET, x, y, width);
        self.link(end + 10.0, y, "Bu telefonu unut", Action::AskForget, RED);
        y + 18.0
    }

    /// The last message, and the way to type the phone's address by hand.
    fn trouble(&mut self, x: f32, mut y: f32, width: f32) -> f32 {
        if let Some(n) = self.notice.clone() { y = self.banner(&n, AMBER, x, y, width) + 18.0 }
        self.link(x, y, if self.help { "Telefon bulunamıyor mu?  ▴" } else { "Telefon bulunamıyor mu?  ▾" }, Action::Help, QUIET);
        y += 18.0;
        if self.help {
            y += 12.0;
            y += self.painter.text("Telefonda paylaşımı başlat ve orada yazan adresi buraya gir.", Font::Small, QUIET, x, y, width) + 10.0;
            let b = self.painter.measure("Bağlan", Font::Body, 400.0).0 + 36.0;
            self.field(rect(x, y, width - b - 10.0, 40.0), Field::Address, "192.168.1.20");
            self.button(x + width - b, y, "Bağlan", Action::Connect, INK);
            y += 40.0;
        }
        y
    }

    fn page_setup(&mut self, w: f32, top: f32) -> f32 {
        let Some((step, found)) = self.setup.as_ref().map(|s| (s.step.clone(), s.found())) else { return top };
        let width = (w - 48.0).min(460.0);
        let x = (w - width) / 2.0;
        let mut y = top;
        if let Step::Done = step {
            y += self.painter.text("Kontrol kuruldu", Font::Title, LIGHT, x, y, width) + 14.0;
            y += self.painter.text("Telefonda \"Paylaşımı başlat\"a dokun. Bundan sonra her bağlantıda kontrol kendiliğinden açık olur. İstersen telefondaki uygulamadan kapatırsın.", Font::Body, LIGHT, x, y, width) + 14.0;
            y += self.painter.text("Kablosuz hata ayıklama kapatıldı. Telefonda da kapalı göründüğüne bir kez bak.", Font::Small, QUIET, x, y, width) + 20.0;
            self.button(x, y, "Tamam", Action::CloseSetup, INK);
            return y + 40.0;
        }
        y += self.painter.text("Bilgisayardan kontrolü kur", Font::Title, LIGHT, x, y, width) + 6.0;
        y += self.painter.text("Bir kez yapılır. Telefondaki kodu yazarak bu bilgisayarın telefonu kullanmasına izin verirsin. Android 11 veya üstü gerekir. Ev ağında yap.", Font::Small, QUIET, x, y, width) + 18.0;
        y = self.steps(&["Telefonda Ayarlar > Telefon hakkında > \"Yapım numarası\"na 7 kez dokun.",
            "Ayarlarda \"Kablosuz hata ayıklama\"yı ara, aç ve içine gir.",
            "\"Eşleme kodu ile cihaz eşle\"ye dokun. Çıkan kodu buraya yaz, gerisi kendiliğinden olur. Pencereyi kapatma."], x, y, width) + 8.0;
        if let Step::Working(what) = step {
            for i in 0..3 { self.painter.dot(x + 5.0 + i as f32 * 14.0, y + 10.0, 4.0, if self.tick % 3 == i { BLUE } else { EDGE }) }
            return y + self.painter.text(what, Font::Body, LIGHT, x + 48.0, y, width - 48.0);
        }
        self.field(rect(x, y, 150.0, 40.0), Field::Code, "6 haneli kod");
        let ready = !found.pair.is_empty();
        let (says, ink) = if ready { ("Telefon bulundu.", GREEN) } else { ("Telefondaki pencere aranıyor…", QUIET) };
        self.painter.text(says, Font::Small, ink, x + 164.0, y + 11.0, width - 164.0);
        y += 52.0;
        if !ready {
            y += self.painter.text("Bulunamazsa telefondaki adresleri yaz: önce kodun altındaki, sonra Kablosuz hata ayıklama sayfasındaki.", Font::Small, QUIET, x, y, width) + 10.0;
            let half = (width - 10.0) / 2.0;
            self.field(rect(x, y, half, 40.0), Field::PairAt, "192.168.1.20:41234");
            self.field(rect(x + half + 10.0, y, half, 40.0), Field::ConnectAt, "192.168.1.20:37001");
            y += 52.0;
        }
        if let Step::Failed(e) = &step { y = self.banner(e, AMBER, x, y, width) + 12.0 }
        y += 4.0;
        let next = self.button(x, y, "Kur", Action::Install, INK) + 10.0;
        self.button(next, y, "Yalnızca izle", Action::CloseSetup, LIGHT);
        y + 40.0
    }

    fn paint_live(&mut self, w: f32, h: f32) {
        let l = self.live.as_ref().unwrap();
        let (control, sound) = (l.control, l.sound);
        let speaker = if self.muted() { ("\u{E74F}", "Ses kapalı", Action::Mute) } else { ("\u{E767}", "Ses açık", Action::Mute) };
        // Right of the code, where there is a header; in the bar otherwise.
        let edge = if sound { w - 40.0 } else { w };
        if self.windowed.is_none() {
            let p = &self.painter;
            p.dot(19.0, HEADER / 2.0, 4.5, GREEN);
            // The words only where there is room for them.
            let label = if w >= 560.0 { "Güvenlik kodu" } else { "Kod" };
            let (cw, lw) = (p.measure(&l.code, Font::Mono, 400.0).0, p.measure(label, Font::Small, 400.0).0);
            p.text(&l.code, Font::Mono, LIGHT, edge - cw - 14.0, 13.0, cw + 4.0);
            p.text(label, Font::Small, QUIET, edge - cw - lw - 22.0, 13.0, lw + 4.0);
            let end = edge - cw - lw - 38.0;
            let x = 32.0 + p.line(&l.name, Font::Strong, LIGHT, 32.0, 11.0, end - 32.0) + 12.0;
            let ms = l.rtt.map(|r| format!("{} ms", (r.as_secs_f32() * 1000.0).round().max(1.0))).unwrap_or_default();
            let detail = format!("{}   {ms}", l.address);
            let fits = |s: &str| x + p.measure(s, Font::Small, 1000.0).0 < end;
            if let Some(s) = [detail.trim_end(), &ms].into_iter().find(|s| fits(s)) { p.text(s, Font::Small, QUIET, x, 13.0, 1000.0); }
            if sound {
                let r = rect(w - 44.0, 4.0, 38.0, HEADER - 8.0);
                let fill = if self.down == Some(Action::Mute) { Some(EDGE) } else if self.hover == Some(Action::Mute) { Some(HOVER) } else { None };
                if let Some(c) = fill { self.painter.fill(r, 9.0, c) }
                self.painter.centered(speaker.0, Font::Icon, if self.muted() { QUIET } else { BLUE }, r);
                self.hits.push((r, Action::Mute));
            }
        } else if self.peek.is_none() { return }

        let top = h - FOOTER;
        let full = if self.windowed.is_some() { ("\u{E73F}", "Çık (F11)", Action::Fullscreen) } else { ("\u{E740}", "Tam ekran", Action::Fullscreen) };
        if control == Some(Control::On) {
            let keys = [("\u{E72B}", "Geri", Action::Key(1)), ("\u{E80F}", "Ana ekran", Action::Key(2)), ("\u{E71A}", "Görevler", Action::Key(3)),
                ("\u{EA8F}", "Bildirim", Action::Key(14)), ("\u{E993}", "Ses −", Action::Key(5)), ("\u{E995}", "Ses +", Action::Key(4)), full];
            let keys = keys.into_iter().chain((sound && self.windowed.is_some()).then_some(speaker)).collect::<Vec<_>>();
            let each = ((w - 12.0) / keys.len() as f32).min(84.0);
            let mut x = (w - each * keys.len() as f32) / 2.0;
            for k in keys { self.bar_key(x, top, each, k); x += each }
            return;
        }
        // Nothing to press on the phone: say why, and offer the way to change it.
        let each = 74.0;
        self.bar_key(w - each - 6.0, top, each, full);
        let mut end = w - each - 18.0;
        let says = match control {
            None | Some(Control::On) => return,
            Some(Control::NotInstalled) => "Şu an yalnızca görüntü. Dokunmak ve yazmak için kontrolü kur.",
            Some(Control::NoPermission) => "Kontrol için telefondaki uygulamada \"Kontrol iznini aç\"a dokun.",
            Some(Control::Off) => "Kontrol kapalı. Telefondaki uygulamadan açabilirsin.",
        };
        if control == Some(Control::NotInstalled) && addon::folder().is_some() {
            let b = self.painter.measure("Kur", Font::Body, 400.0).0 + 36.0;
            self.button(end - b, top + 9.0, "Kur", Action::Setup, INK);
            end -= b + 14.0;
        }
        let (_, th) = self.painter.measure(says, Font::Small, end - 16.0);
        self.painter.text(says, Font::Small, LIGHT, 16.0, top + (FOOTER - th) / 2.0, end - 16.0);
    }
    fn bar_key(&mut self, x: f32, top: f32, each: f32, (icon, label, a): (&str, &str, Action)) {
        let r = rect(x, top + 3.0, each, FOOTER - 6.0);
        let fill = if self.down == Some(a) { Some(EDGE) } else if self.hover == Some(a) { Some(HOVER) } else { None };
        if let Some(c) = fill { self.painter.fill(rect(x + 2.0, r.top, each - 4.0, FOOTER - 6.0), 9.0, c) }
        self.painter.centered(icon, Font::Icon, LIGHT, rect(x, top + 6.0, each, 26.0));
        self.painter.centered(label, Font::Label, QUIET, rect(x, top + 33.0, each, 16.0));
        self.hits.push((r, a));
    }

    fn hit(&self, x: i32, y: i32) -> Option<Action> {
        let k = self.scale();
        self.hits.iter().find(|(r, _)| inside(r, x as f32 / k, y as f32 / k)).map(|(_, a)| *a)
    }
}

fn clipboard(hwnd: HWND) -> String {
    const UNICODE_TEXT: u32 = 13;
    unsafe {
        if OpenClipboard(Some(hwnd)).is_err() { return String::new() }
        let text = GetClipboardData(UNICODE_TEXT).ok().and_then(|h| {
            let g = HGLOBAL(h.0);
            let p = GlobalLock(g) as *const u16;
            if p.is_null() { return None }
            let all = std::slice::from_raw_parts(p, GlobalSize(g) / 2);
            let s = String::from_utf16_lossy(all.split(|c| *c == 0).next().unwrap_or_default());
            let _ = GlobalUnlock(g);
            Some(s)
        });
        let _ = CloseClipboard();
        text.unwrap_or_default()
    }
}

fn point(l: LPARAM) -> (i32, i32) { (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32) }

extern "system" fn main_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_NOTE => {
                loop {
                    let Some(n) = with(|a| a.mail.notes.lock().unwrap().pop_front()).flatten() else { break };
                    with(|a| a.note(n));
                }
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                BeginPaint(hwnd, &mut ps);
                with(|a| a.paint());
                let _ = EndPaint(hwnd, &ps);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_SIZE => if with(|a| a.layout()).is_none() { let _ = PostMessageW(Some(hwnd), WM_LAYOUT, WPARAM(0), LPARAM(0)); },
            WM_LAYOUT => { with(|a| a.layout()); }
            WM_GETMINMAXINFO => {
                let k = GetDpiForWindow(hwnd) as f32 / 96.0;
                (*(lp.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: (400.0 * k) as i32, y: (480.0 * k) as i32 };
            }
            WM_DPICHANGED => {
                let r = *(lp.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            WM_SIZING => { with(|a| a.keep_shape(wp.0 as u32, &mut *(lp.0 as *mut RECT))); return LRESULT(1) }
            WM_TIMER => { with(|a| a.beat()); }
            WM_SETCURSOR if lp.0 as u32 & 0xffff == HTCLIENT && wp.0 == hwnd.0 as usize => {
                let mut p = POINT::default();
                let _ = (GetCursorPos(&mut p), ScreenToClient(hwnd, &mut p));
                let id = match with(|a| a.hit(p.x, p.y)).flatten() { Some(Action::Type(_)) => IDC_IBEAM, Some(_) => IDC_HAND, None => IDC_ARROW };
                SetCursor(LoadCursorW(None, id).ok());
                return LRESULT(1);
            }
            WM_MOUSEMOVE => {
                let (x, y) = point(lp);
                with(|a| { let h = a.hit(x, y); if h != a.hover { a.hover = h; a.refresh() } });
                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 });
            }
            WM_MOUSELEAVE => { with(|a| { a.hover = None; a.refresh() }); }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let (x, y) = point(lp);
                with(|a| { a.down = a.hit(x, y); a.ring = false; a.focus = a.down.filter(|d| matches!(d, Action::Type(_))); a.refresh() });
                SetCapture(hwnd);
            }
            WM_LBUTTONUP => {
                let (x, y) = point(lp);
                let _ = ReleaseCapture();
                with(|a| {
                    let (down, up) = (a.down.take(), a.hit(x, y));
                    if let Some(up) = up.filter(|u| down == Some(*u)) { a.act(up) }
                    a.refresh();
                });
            }
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                let (x, y) = point(lp);
                let delta = (wp.0 >> 16) as i16;
                with(|a| if a.mirroring() { a.wheel(POINT { x, y }, delta, msg == WM_MOUSEHWHEEL) } else { a.scroll -= delta as f32 * 0.5; a.refresh() });
            }
            WM_KEYDOWN => { if with(|a| a.key_down(VIRTUAL_KEY(wp.0 as u16))) != Some(true) { return DefWindowProcW(hwnd, msg, wp, lp) } }
            WM_CHAR => { with(|a| a.char(wp.0 as u16)); }
            WM_DESTROY => {
                if let Some(Some(app)) = APP.with(|a| a.try_borrow_mut().ok().map(|mut a| a.take())) { 
                    if let Some(s) = &app.session { s.close() }
                    if let Some(s) = &app.setup { s.closed.store(true, Ordering::Relaxed); addon::stop(&s.dir) }
                }
                PostQuitMessage(0);
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        LRESULT(0)
    }
}

extern "system" fn stage_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEMOVE | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                let (x, y) = point(lp);
                with(|a| a.stage_mouse(msg, x, y));
                if msg != WM_MOUSEMOVE && let Ok(parent) = GetParent(hwnd) { let _ = SetFocus(Some(parent)); }
            }
            WM_CAPTURECHANGED => {
                let mut p = POINT::default();
                let _ = (GetCursorPos(&mut p), ScreenToClient(hwnd, &mut p));
                with(|a| a.stage_mouse(msg, p.x, p.y));
            }
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        LRESULT(0)
    }
}
