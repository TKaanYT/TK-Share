//! Small drawing kit on top of Direct2D: text, panels and buttons that remember where they are.
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::{Common::*, *};
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{HSTRING, Result, w};
use windows_numerics::Vector2;

pub const BG: u32 = 0x0e1116;
pub const PANEL: u32 = 0x181d25;
pub const HOVER: u32 = 0x262d38;
pub const EDGE: u32 = 0x343d4b;
pub const LIGHT: u32 = 0xe8ecf2;
pub const QUIET: u32 = 0x9aa5b4;
pub const BLUE: u32 = 0x7fb4ff;
pub const INK: u32 = 0x08234a;
pub const GREEN: u32 = 0x2fbf71;
pub const AMBER: u32 = 0xe8a33d;
pub const RED: u32 = 0xff8f86;
pub const WHITE: u32 = 0xffffff;

#[derive(Clone, Copy)]
pub enum Font { Title, Strong, Body, Small, Mono, Icon, Label }

pub fn color(c: u32) -> D2D1_COLOR_F {
    let f = |s: u32| (c >> s & 255) as f32 / 255.0;
    D2D1_COLOR_F { r: f(16), g: f(8), b: f(0), a: 1.0 }
}
pub fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F { D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h } }
pub fn inside(r: &D2D_RECT_F, x: f32, y: f32) -> bool { x >= r.left && x < r.right && y >= r.top && y < r.bottom }

pub struct Painter { factory: ID2D1Factory, write: IDWriteFactory, target: Option<ID2D1HwndRenderTarget> }

impl Painter {
    pub fn new() -> Result<Self> {
        unsafe {
            Ok(Self {
                factory: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
                write: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
                target: None,
            })
        }
    }

    pub fn begin(&mut self, hwnd: HWND, size: (u32, u32), dpi: f32) -> Result<()> {
        unsafe {
            if self.target.is_none() {
                let props = D2D1_RENDER_TARGET_PROPERTIES {
                    // The interface repaints rarely; drawing it without the graphics card keeps memory low.
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE, ..Default::default()
                };
                let window = D2D1_HWND_RENDER_TARGET_PROPERTIES { hwnd, pixelSize: D2D_SIZE_U { width: size.0, height: size.1 }, ..Default::default() };
                self.target = Some(self.factory.CreateHwndRenderTarget(&props, &window)?);
            }
            let t = self.target.as_ref().unwrap();
            t.Resize(&D2D_SIZE_U { width: size.0, height: size.1 })?;
            t.SetDpi(dpi, dpi);
            t.BeginDraw();
        }
        self.clear();
        Ok(())
    }
    pub fn clear(&self) { unsafe { self.t().Clear(Some(&color(BG))) } }
    pub fn end(&mut self) {
        if let Some(t) = &self.target && unsafe { t.EndDraw(None, None) }.is_err() { self.target = None }
    }

    fn t(&self) -> &ID2D1HwndRenderTarget { self.target.as_ref().unwrap() }
    fn brush(&self, c: u32) -> ID2D1SolidColorBrush { unsafe { self.t().CreateSolidColorBrush(&color(c), None).unwrap() } }

    pub fn fill(&self, r: D2D_RECT_F, radius: f32, c: u32) {
        unsafe { self.t().FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &self.brush(c)) }
    }
    pub fn outline(&self, r: D2D_RECT_F, radius: f32, c: u32) {
        unsafe { self.t().DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &self.brush(c), 1.5, None) }
    }
    pub fn dot(&self, x: f32, y: f32, r: f32, c: u32) { self.fill(rect(x - r, y - r, 2.0 * r, 2.0 * r), r, c) }

    pub fn qr(&self, r: D2D_RECT_F, text: &str) {
        let Ok(code) = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium) else { return };
        self.fill(r, 14.0, WHITE);
        let n = code.size();
        // Whole screen pixels per square, or some squares come out wider than others.
        let mut dpi = (96.0, 96.0);
        unsafe { self.t().GetDpi(&mut dpi.0, &mut dpi.1) }
        let s = dpi.0 / 96.0;
        let k = ((r.right - r.left) * s / (n + 6) as f32).floor() / s;
        let left = ((r.left + r.right - n as f32 * k) / 2.0 * s).round() / s;
        let top = ((r.top + r.bottom - n as f32 * k) / 2.0 * s).round() / s;
        let ink = self.brush(0);
        unsafe {
            self.t().SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
            for y in 0..n { for x in 0..n { if code.get_module(x, y) {
                self.t().FillRectangle(&rect(left + x as f32 * k, top + y as f32 * k, k, k), &ink);
            } } }
            self.t().SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
    }

    fn layout(&self, s: &str, f: Font, width: f32) -> IDWriteTextLayout {
        let ui = w!("Segoe UI");
        let (family, weight, size) = match f {
            Font::Title => (ui, DWRITE_FONT_WEIGHT_SEMI_BOLD, 23.0),
            Font::Strong => (ui, DWRITE_FONT_WEIGHT_SEMI_BOLD, 15.0),
            Font::Body => (ui, DWRITE_FONT_WEIGHT_NORMAL, 15.0),
            Font::Small => (ui, DWRITE_FONT_WEIGHT_NORMAL, 13.0),
            Font::Mono => (w!("Consolas"), DWRITE_FONT_WEIGHT_NORMAL, 15.0),
            Font::Icon => (w!("Segoe MDL2 Assets"), DWRITE_FONT_WEIGHT_NORMAL, 18.0),
            Font::Label => (ui, DWRITE_FONT_WEIGHT_NORMAL, 11.0),
        };
        unsafe {
            let format = self.write.CreateTextFormat(family, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("tr-tr")).unwrap();
            self.write.CreateTextLayout(&HSTRING::from(s), &format, width.max(1.0), 10000.0).unwrap()
        }
    }
    pub fn measure(&self, s: &str, f: Font, width: f32) -> (f32, f32) {
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { let _ = self.layout(s, f, width).GetMetrics(&mut m); }
        (m.width, m.height)
    }
    pub fn text_width(&self, s: &str) -> f32 { self.measure(s, Font::Small, 1000.0).0 }
    /// Draws wrapped text and returns its height.
    pub fn text(&self, s: &str, f: Font, c: u32, x: f32, y: f32, width: f32) -> f32 {
        unsafe { self.t().DrawTextLayout(Vector2 { x, y }, &self.layout(s, f, width), &self.brush(c), D2D1_DRAW_TEXT_OPTIONS_CLIP) }
        self.measure(s, f, width).1
    }
    /// One line that ends in "…" when it does not fit. Returns the width it took.
    pub fn line(&self, s: &str, f: Font, c: u32, x: f32, y: f32, width: f32) -> f32 {
        let l = self.layout(s, f, width);
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe {
            let _ = l.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            if let Ok(dots) = self.write.CreateEllipsisTrimmingSign(&l) {
                let _ = l.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &dots);
            }
            let _ = l.GetMetrics(&mut m);
            self.t().DrawTextLayout(Vector2 { x, y }, &l, &self.brush(c), D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
        m.width.min(width)
    }
    /// One centred line.
    pub fn centered(&self, s: &str, f: Font, c: u32, r: D2D_RECT_F) {
        let (w, h) = self.measure(s, f, 10000.0);
        self.text(s, f, c, (r.left + r.right - w) / 2.0, (r.top + r.bottom - h) / 2.0, w + 2.0);
    }
}
