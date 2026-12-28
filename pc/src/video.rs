//! H.264 from the phone to the window, decoded and drawn by the graphics card.
use std::mem::ManuallyDrop;
use std::time::{Duration, Instant};
use tkshare::live::Pace;
use std::sync::{Arc, atomic::{AtomicBool, AtomicUsize, Ordering}, mpsc};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::{Common::*, *};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
use windows::core::{Interface, Result};

/// Where a picture of `w`x`h` sits, centred and undistorted, in an area of `cw`x`ch`.
pub fn fit(w: u32, h: u32, cw: i32, ch: i32) -> (i32, i32, i32, i32) {
    let k = (cw as f32 / w.max(1) as f32).min(ch as f32 / h.max(1) as f32);
    let (pw, ph) = ((w as f32 * k).round() as i32, (h as f32 * k).round() as i32);
    ((cw - pw) / 2, (ch - ph) / 2, pw.max(1), ph.max(1))
}

enum Job { Config(Vec<u8>), Frame(Vec<u8>, Instant), Redraw }

/// Decoding is many times faster than the phone makes pictures, so a burst after a Wi-Fi hiccup is caught up with.
const MOST_WAITING: usize = 150;

/// Handle to the video thread; dropping it ends the thread and frees the graphics memory.
#[derive(Clone)]
pub struct Screen { jobs: mpsc::Sender<Job>, waiting: Arc<AtomicUsize>, skipping: Arc<AtomicBool> }

impl Screen {
    pub fn start(hwnd: HWND, want_key: impl Fn() + Send + 'static, report: impl Fn(u32, Duration) + Send + 'static, failed: impl Fn(String) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        let waiting = Arc::new(AtomicUsize::new(0));
        let (w, target) = (waiting.clone(), hwnd.0 as isize);
        std::thread::spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let _ = MFStartup(MF_VERSION, MFSTARTUP_LITE);
            if let Err(e) = serve(HWND(target as _), rx, &w, &want_key, &report) { failed(e.message()) }
            let _ = MFShutdown();
            CoUninitialize();
        });
        Self { jobs: tx, waiting, skipping: Default::default() }
    }

    pub fn config(&self, body: Vec<u8>) { let _ = self.jobs.send(Job::Config(body)); }
    pub fn redraw(&self) { let _ = self.jobs.send(Job::Redraw); }

    /// False when the picture fell behind and a fresh full picture is needed.
    pub fn frame(&self, body: Vec<u8>) -> bool {
        if body.len() < 10 { return true }
        if body[0] == 1 { self.skipping.store(false, Ordering::Relaxed) }
        else if self.skipping.load(Ordering::Relaxed) { return true }
        else if self.waiting.load(Ordering::Relaxed) > MOST_WAITING { self.skipping.store(true, Ordering::Relaxed); return false }
        self.waiting.fetch_add(1, Ordering::Relaxed);
        let _ = self.jobs.send(Job::Frame(body, Instant::now()));
        true
    }
}

unsafe fn serve(hwnd: HWND, jobs: mpsc::Receiver<Job>, waiting: &AtomicUsize, want_key: &impl Fn(), report: &impl Fn(u32, Duration)) -> Result<()> { unsafe {
    let mut gpu = Gpu::new(hwnd)?;
    let mut decoder: Option<Decoder> = None;
    let mut csd = Vec::new();
    let mut errors = 0;
    let start = Instant::now();
    let ms = |t: Instant| t.duration_since(start).as_secs_f64() * 1000.0;
    let mut pace = Pace::default();
    let (mut told, mut last, mut shown, mut longest) = (start, start, 0, Duration::ZERO);
    for job in jobs {
        match job {
            Job::Config(b) if b.len() > 4 => {
                let (w, h) = (u16::from_be_bytes([b[0], b[1]]) as u32, u16::from_be_bytes([b[2], b[3]]) as u32);
                csd = b[4..].to_vec();
                gpu.last = None;
                decoder = Some(Decoder::new(&gpu, w, h)?);
            }
            Job::Config(_) => {}
            Job::Redraw => gpu.present()?,
            Job::Frame(b, came) => {
                waiting.fetch_sub(1, Ordering::Relaxed);
                let Some(d) = &mut decoder else { continue };
                let pts = i64::from_be_bytes(b[1..9].try_into().unwrap());
                // A picture that waited in line is late already; one that came early is held back.
                if waiting.load(Ordering::Relaxed) < 3 { std::thread::sleep(pace.hold(pts as f64 / 1000.0, ms(came), ms(Instant::now()))) }
                else { pace.hold(pts as f64 / 1000.0, ms(came), ms(came)); }
                let head: &[u8] = if b[0] == 1 { &csd } else { &[] };
                match d.decode(&[head, &b[9..]], pts * 10) {
                    Ok(Some(picture)) => {
                        errors = 0;
                        gpu.last = Some(picture);
                        // More pictures are already here: show only the newest.
                        if waiting.load(Ordering::Relaxed) < 2 {
                            gpu.present()?;
                            shown += 1;
                            longest = longest.max(last.elapsed());
                            last = Instant::now();
                        }
                        if told.elapsed() > Duration::from_secs(1) {
                            report(shown, longest);
                            (told, shown, longest) = (Instant::now(), 0, Duration::ZERO);
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        errors += 1;
                        if errors > 5 { return Err(e) }
                        decoder = Some(Decoder::new(&gpu, d.width, d.height)?);
                        want_key();
                    }
                }
            }
        }
    }
    Ok(())
} }

/// How the phone wrote its colours.
#[derive(Clone, Copy, PartialEq)]
struct Colors { bt601: bool, full: bool }

impl Colors {
    /// Rows of the YCbCr to RGB matrix with the offsets folded in.
    fn rows(self) -> [[f32; 4]; 3] {
        let (kr, kb) = if self.bt601 { (0.299, 0.114) } else { (0.2126, 0.0722) };
        let kg = 1.0 - kr - kb;
        let (ys, y0, cs) = if self.full { (1.0, 0.0, 1.0) } else { (255.0 / 219.0, 16.0 / 255.0, 255.0 / 224.0) };
        let row = |cb: f32, cr: f32| {
            let (cb, cr) = (cb * cs, cr * cs);
            [ys, cb, cr, -ys * y0 - (cb + cr) * 128.0 / 255.0]
        };
        [
            row(0.0, 2.0 * (1.0 - kr)),
            row(-2.0 * kb * (1.0 - kb) / kg, -2.0 * kr * (1.0 - kr) / kg),
            row(2.0 * (1.0 - kb), 0.0),
        ]
    }
}

#[repr(C)]
struct Settings { footprint: [f32; 2], chroma_shift: f32, taps: f32, rows: [[f32; 4]; 3] }

struct Picture { sample: IMFSample, width: u32, height: u32, colors: Colors }

/// The current picture where the shader can read it.
struct Plane { size: (u32, u32), texture: ID3D11Texture2D, views: [Option<ID3D11ShaderResourceView>; 2] }

struct Gpu {
    hwnd: HWND,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    manager: IMFDXGIDeviceManager,
    swap: IDXGISwapChain1,
    size: (u32, u32),
    vertex: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    sampler: ID3D11SamplerState,
    settings: ID3D11Buffer,
    plane: Option<Plane>,
    last: Option<Picture>,
}

impl Gpu {
    unsafe fn new(hwnd: HWND) -> Result<Self> { unsafe {
        let mut device = None;
        D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, None)?;
        let device: ID3D11Device = device.unwrap();
        let _ = device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
        let (mut token, mut manager) = (0, None);
        MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
        let manager: IMFDXGIDeviceManager = manager.unwrap();
        manager.ResetDevice(&device, token)?;

        let dxgi: IDXGIDevice1 = device.cast()?;
        let _ = dxgi.SetMaximumFrameLatency(1);
        let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
        let size = client(hwnd);
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: size.0, Height: size.1, Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT, BufferCount: 2,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD, ..Default::default()
        };
        let swap = factory.CreateSwapChainForHwnd(&device, hwnd, &desc, None, None)?;
        factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER)?;

        let (mut vertex, mut pixel, mut sampler, mut settings) = (None, None, None, None);
        device.CreateVertexShader(include_bytes!(concat!(env!("OUT_DIR"), "/vs.cso")), None, Some(&mut vertex))?;
        device.CreatePixelShader(include_bytes!(concat!(env!("OUT_DIR"), "/ps.cso")), None, Some(&mut pixel))?;
        device.CreateSamplerState(&D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR, AddressU: D3D11_TEXTURE_ADDRESS_CLAMP, AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP, ..Default::default()
        }, Some(&mut sampler))?;
        device.CreateBuffer(&D3D11_BUFFER_DESC {
            ByteWidth: size_of::<Settings>() as u32, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default()
        }, None, Some(&mut settings))?;
        Ok(Self {
            hwnd, context: device.GetImmediateContext()?, device, manager, swap, size,
            vertex: vertex.unwrap(), pixel: pixel.unwrap(), sampler: sampler.unwrap(), settings: settings.unwrap(),
            plane: None, last: None,
        })
    } }

    unsafe fn plane(&self, size: (u32, u32)) -> Result<Plane> { unsafe {
        let mut texture = None;
        self.device.CreateTexture2D(&D3D11_TEXTURE2D_DESC {
            Width: size.0, Height: size.1, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_NV12,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default()
        }, None, Some(&mut texture))?;
        let texture: ID3D11Texture2D = texture.unwrap();
        let mut views = [None, None];
        for (view, format) in views.iter_mut().zip([DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8_UNORM]) {
            let mut d = D3D11_SHADER_RESOURCE_VIEW_DESC { Format: format, ViewDimension: D3D_SRV_DIMENSION_TEXTURE2D, ..Default::default() };
            d.Anonymous.Texture2D = D3D11_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1 };
            self.device.CreateShaderResourceView(&texture, Some(&d), Some(view))?;
        }
        Ok(Plane { size, texture, views })
    } }

    unsafe fn present(&mut self) -> Result<()> { unsafe {
        let Some(p) = &self.last else { return Ok(()) };
        let c = &self.context;
        let size = client(self.hwnd);
        if size != self.size {
            c.OMSetRenderTargets(None, None);
            self.swap.ResizeBuffers(0, size.0, size.1, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
            self.size = size;
        }
        // The decoder works on sizes rounded up to its blocks; only the real picture is copied.
        let even = (p.width.next_multiple_of(2), p.height.next_multiple_of(2));
        if self.plane.as_ref().is_none_or(|s| s.size != even) { self.plane = Some(self.plane(even)?) }
        let plane = self.plane.as_ref().unwrap();
        let buffer: IMFDXGIBuffer = p.sample.GetBufferByIndex(0)?.cast()?;
        let mut raw = std::ptr::null_mut();
        buffer.GetResource(&ID3D11Texture2D::IID, &mut raw)?;
        let decoded = ID3D11Texture2D::from_raw(raw);
        let area = D3D11_BOX { left: 0, top: 0, front: 0, right: even.0, bottom: even.1, back: 1 };
        c.CopySubresourceRegion(&plane.texture, 0, 0, 0, 0, &decoded, buffer.GetSubresourceIndex()?, Some(&area));

        let (x, y, w, h) = fit(p.width, p.height, size.0 as i32, size.1 as i32);
        let settings = Settings {
            footprint: [1.0 / w as f32, 1.0 / h as f32],
            chroma_shift: 0.5 / even.0 as f32,
            taps: (p.width as f32 / w as f32).ceil().clamp(1.0, 4.0),
            rows: p.colors.rows(),
        };
        c.UpdateSubresource(&self.settings, 0, None, &settings as *const _ as _, 0, 0);
        let back: ID3D11Texture2D = self.swap.GetBuffer(0)?;
        let mut target = None;
        self.device.CreateRenderTargetView(&back, None, Some(&mut target))?;
        c.ClearRenderTargetView(target.as_ref().unwrap(), &[0.055, 0.067, 0.086, 1.0]); // the window's own colour, so spare room does not show as bars
        c.OMSetRenderTargets(Some(&[target]), None);
        c.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: x as f32, TopLeftY: y as f32, Width: w as f32, Height: h as f32, MinDepth: 0.0, MaxDepth: 1.0 }]));
        c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        c.VSSetShader(&self.vertex, None);
        c.PSSetShader(&self.pixel, None);
        c.PSSetConstantBuffers(0, Some(&[Some(self.settings.clone())]));
        c.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
        c.PSSetShaderResources(0, Some(&plane.views));
        c.Draw(3, 0);
        // No waiting for the screen: Windows shows the newest picture without tearing.
        self.swap.Present(0, DXGI_PRESENT(0)).ok()
    } }
}

fn client(hwnd: HWND) -> (u32, u32) {
    let mut r = RECT::default();
    unsafe { let _ = GetClientRect(hwnd, &mut r); }
    (r.right.max(1) as u32, r.bottom.max(1) as u32)
}

struct Decoder { mft: IMFTransform, width: u32, height: u32, colors: Colors }

impl Decoder {
    unsafe fn new(gpu: &Gpu, width: u32, height: u32) -> Result<Self> { unsafe {
        let mft: IMFTransform = CoCreateInstance(&CLSID_MSH264DecoderMFT, None, CLSCTX_INPROC_SERVER)?;
        mft.GetAttributes()?.SetUINT32(&MF_LOW_LATENCY, 1)?;
        mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, gpu.manager.as_raw() as usize)?;
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
        t.SetUINT64(&MF_MT_FRAME_SIZE, (width as u64) << 32 | height as u64)?;
        t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        mft.SetInputType(0, &t, 0)?;
        let mut d = Self { mft, width, height, colors: Colors { bt601: false, full: false } };
        d.choose_output()?;
        d.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
        d.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        Ok(d)
    } }

    unsafe fn choose_output(&mut self) -> Result<()> { unsafe {
        for i in 0.. {
            let t = self.mft.GetOutputAvailableType(0, i)?;
            if t.GetGUID(&MF_MT_SUBTYPE)? != MFVideoFormat_NV12 { continue }
            self.colors = Colors {
                full: t.GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE).is_ok_and(|r| r == MFNominalRange_0_255.0 as u32),
                bt601: t.GetUINT32(&MF_MT_YUV_MATRIX).is_ok_and(|m| m == MFVideoTransferMatrix_BT601.0 as u32),
            };
            return self.mft.SetOutputType(0, &t, 0);
        }
        unreachable!()
    } }

    /// Newest finished picture, if this input completed one.
    unsafe fn decode(&mut self, parts: &[&[u8]], time: i64) -> Result<Option<Picture>> { unsafe {
        let size: usize = parts.iter().map(|p| p.len()).sum();
        let buffer = MFCreateMemoryBuffer(size as u32)?;
        let mut at = std::ptr::null_mut();
        buffer.Lock(&mut at, None, None)?;
        for p in parts { std::ptr::copy_nonoverlapping(p.as_ptr(), at, p.len()); at = at.add(p.len()); }
        buffer.Unlock()?;
        buffer.SetCurrentLength(size as u32)?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        sample.SetSampleTime(time)?;
        let mut newest = None;
        if let Err(e) = self.mft.ProcessInput(0, &sample, 0) {
            if e.code() != MF_E_NOTACCEPTING { return Err(e) }
            newest = self.collect()?;
            self.mft.ProcessInput(0, &sample, 0)?;
        }
        Ok(self.collect()?.or(newest))
    } }

    unsafe fn collect(&mut self) -> Result<Option<Picture>> { unsafe {
        let mut newest = None;
        loop {
            let mut out = [MFT_OUTPUT_DATA_BUFFER::default()];
            let mut status = 0;
            let r = self.mft.ProcessOutput(0, &mut out, &mut status);
            let sample = ManuallyDrop::take(&mut out[0].pSample);
            ManuallyDrop::drop(&mut out[0].pEvents);
            match r {
                Ok(()) => if let Some(sample) = sample {
                    newest = Some(Picture { sample, width: self.width, height: self.height, colors: self.colors });
                },
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(newest),
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => self.choose_output()?,
                Err(e) => return Err(e),
            }
        }
    } }
}
