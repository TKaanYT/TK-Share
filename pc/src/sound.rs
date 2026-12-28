//! The phone's sound: AAC from the phone, decoded by Windows, played on the default speaker.
use std::mem::ManuallyDrop;
use std::sync::mpsc::{self, TryRecvError};
use std::time::{Duration, Instant};
use tkshare::live::{RATE, Reserve};
use windows::Win32::Foundation::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::core::{Result, w};

enum Job { Config(Vec<u8>), Frame(Vec<u8>) }

/// Handle to the sound thread; dropping the last one ends it.
#[derive(Clone)]
pub struct Sound { jobs: mpsc::Sender<Job> }

impl Sound {
    /// `report` gets the reserve in seconds, the gaps so far and the loudness, once a second.
    pub fn start(report: impl Fn(f32, u32, f32) + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let _ = MFStartup(MF_VERSION, MFSTARTUP_LITE);
            let mut task = 0;
            let _ = AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task);
            serve(&rx, &report);
            let _ = MFShutdown();
            CoUninitialize();
        });
        Self { jobs: tx }
    }
    pub fn config(&self, b: Vec<u8>) { let _ = self.jobs.send(Job::Config(b)); }
    /// Empty: the phone fell silent.
    pub fn frame(&self, b: Vec<u8>) { let _ = self.jobs.send(Job::Frame(b)); }
}

unsafe fn serve(jobs: &mpsc::Receiver<Job>, report: &impl Fn(f32, u32, f32)) { unsafe {
    let mut reserve = Reserve::default();
    let mut decoder: Option<Aac> = None;
    let mut speaker: Option<Speaker> = None;
    let (mut retry, mut told) = (Instant::now(), Instant::now());
    let mut loudest = 0.0f32;
    loop {
        // Nothing to play yet: sleep until something comes.
        if decoder.is_none() { match jobs.recv() { Ok(Job::Config(c)) => decoder = Aac::new(&c).ok(), Ok(_) => continue, Err(_) => return } }
        loop {
            match jobs.try_recv() {
                Ok(Job::Config(c)) => decoder = Aac::new(&c).ok(),
                Ok(Job::Frame(b)) if b.is_empty() => reserve.end(),
                Ok(Job::Frame(b)) => if let Some(Ok(s)) = decoder.as_mut().map(|d| d.decode(&b)) {
                    loudest = s.iter().fold(loudest, |m, s| m.max(s[0].abs()));
                    reserve.push(s);
                },
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        if told.elapsed() > Duration::from_secs(1) {
            told = Instant::now();
            report(reserve.seconds(), reserve.gaps, std::mem::take(&mut loudest));
            // Headphones plugged in: go where Windows plays now.
            if speaker.as_ref().is_some_and(|s| default_device().is_ok_and(|(_, id)| id != s.id)) { speaker = None }
        }
        if speaker.is_none() && Instant::now() >= retry {
            retry = Instant::now() + Duration::from_secs(1);
            speaker = Speaker::open().ok();
        }
        match &speaker {
            Some(s) => if s.fill(&mut reserve).is_err() { speaker = None },
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
} }

unsafe fn default_device() -> Result<(IMMDevice, String)> { unsafe {
    let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    let d = all.GetDefaultAudioEndpoint(eRender, eConsole)?;
    let id = d.GetId()?;
    let name = id.to_string().unwrap_or_default();
    CoTaskMemFree(Some(id.0 as _));
    Ok((d, name))
} }

struct Speaker { client: IAudioClient, render: IAudioRenderClient, ready: HANDLE, size: u32, id: String }

impl Speaker {
    unsafe fn open() -> Result<Self> { unsafe {
        let (device, id) = default_device()?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let format = WAVEFORMATEX {
            wFormatTag: 3, // 32-bit float
            nChannels: 2, nSamplesPerSec: RATE as u32, nAvgBytesPerSec: RATE as u32 * 8, nBlockAlign: 8, wBitsPerSample: 32, cbSize: 0,
        };
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, 200_000, 0, &format, None)?;
        let ready = CreateEventW(None, false, false, None)?;
        let s = Self { size: client.GetBufferSize()?, render: client.GetService()?, client, ready, id };
        s.client.SetEventHandle(s.ready)?;
        s.client.Start()?;
        Ok(s)
    } }
    /// Waits until the device wants more, then gives it what it has room for.
    unsafe fn fill(&self, from: &mut Reserve) -> Result<()> { unsafe {
        WaitForSingleObject(self.ready, 100);
        let room = self.size - self.client.GetCurrentPadding()?;
        if room == 0 { return Ok(()) }
        let at = self.render.GetBuffer(room)?;
        from.pull(std::slice::from_raw_parts_mut(at as *mut [f32; 2], room as usize));
        self.render.ReleaseBuffer(room, 0)
    } }
}
impl Drop for Speaker {
    fn drop(&mut self) { unsafe { let _ = self.client.Stop(); let _ = CloseHandle(self.ready); } }
}

struct Aac { mft: IMFTransform, out: IMFSample, buffer: IMFMediaBuffer }

impl Aac {
    unsafe fn new(setup: &[u8]) -> Result<Self> { unsafe {
        let mft: IMFTransform = CoCreateInstance(&CLSID_MSAACDecMFT, None, CLSCTX_INPROC_SERVER)?;
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
        t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE as u32)?;
        t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        t.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
        // The end of HEAACWAVEINFO (raw frames, profile not stated), then the phone's setup bytes.
        t.SetBlob(&MF_MT_USER_DATA, &[&[0, 0, 0xfe, 0, 0, 0, 0, 0, 0, 0, 0, 0], setup].concat())?;
        mft.SetInputType(0, &t, 0)?;
        for i in 0.. {
            let t = mft.GetOutputAvailableType(0, i)?;
            if t.GetGUID(&MF_MT_SUBTYPE)? == MFAudioFormat_Float { mft.SetOutputType(0, &t, 0)?; break }
        }
        mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
        let out = MFCreateSample()?;
        let buffer = MFCreateMemoryBuffer(mft.GetOutputStreamInfo(0)?.cbSize.max(64 * 1024))?;
        out.AddBuffer(&buffer)?;
        Ok(Self { mft, out, buffer })
    } }

    unsafe fn decode(&mut self, frame: &[u8]) -> Result<Vec<[f32; 2]>> { unsafe {
        let b = MFCreateMemoryBuffer(frame.len() as u32)?;
        let mut at = std::ptr::null_mut();
        b.Lock(&mut at, None, None)?;
        std::ptr::copy_nonoverlapping(frame.as_ptr(), at, frame.len());
        b.Unlock()?;
        b.SetCurrentLength(frame.len() as u32)?;
        let s = MFCreateSample()?;
        s.AddBuffer(&b)?;
        self.mft.ProcessInput(0, &s, 0)?;
        let mut sound = Vec::new();
        loop {
            self.buffer.SetCurrentLength(0)?;
            let mut out = [MFT_OUTPUT_DATA_BUFFER { pSample: ManuallyDrop::new(Some(self.out.clone())), ..Default::default() }];
            let mut status = 0;
            let r = self.mft.ProcessOutput(0, &mut out, &mut status);
            ManuallyDrop::drop(&mut out[0].pSample);
            ManuallyDrop::drop(&mut out[0].pEvents);
            match r {
                Ok(()) => {
                    let (mut at, mut len) = (std::ptr::null_mut(), 0);
                    self.buffer.Lock(&mut at, None, Some(&mut len))?;
                    sound.extend_from_slice(std::slice::from_raw_parts(at as *const [f32; 2], len as usize / 8));
                    self.buffer.Unlock()?;
                }
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(sound),
                Err(e) => return Err(e),
            }
        }
    } }
}
