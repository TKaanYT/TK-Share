#![windows_subsystem = "windows"]
mod addon;
mod app;
mod paint;
mod sound;
mod store;
mod video;

fn main() {
    if let Err(e) = app::run() {
        let text = windows::core::HSTRING::from(format!("Program başlatılamadı.\n\n{}", e.message()));
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                None, &text, windows::core::w!("TK Share"), windows::Win32::UI::WindowsAndMessaging::MB_ICONERROR);
        }
    }
}
