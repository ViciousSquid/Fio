//! Where the mix goes: the machine's audio device, or nowhere.
//!
//! Python opens the mixer on the UI thread and, after a failure, tries
//! again at most every `MIXER_RETRY_SECONDS` when a sound is asked for (a
//! failed attempt costs ~100 ms there). Here the device is opened, and
//! reopened after a failure or a lost device, by a thread of its own that
//! retries every [`RETRY_SECONDS`]: the UI never waits on the audio stack.
//! While no device is open, sounds are not played (Python's rule: nothing
//! plays and nothing is remembered without a mixer).

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use crate::mixer::Mixer;

/// `ViewAudio.MIXER_RETRY_SECONDS`.
pub const RETRY_SECONDS: f64 = 10.0;

#[derive(Default)]
struct State {
    open: AtomicBool,
    rate: AtomicU32,
    quit: AtomicBool,
    /// The stream reported an error (device gone): reopen.
    lost: AtomicBool,
    wake: (Mutex<()>, Condvar),
}

/// The output: a device thread, or an offline sink.
pub struct Output {
    state: Arc<State>,
    thread: Option<std::thread::JoinHandle<()>>,
    offline: bool,
}

impl Output {
    /// An output that plays nothing and reports itself open: the caller
    /// renders the mixer itself ([`Mixer::render`]): tests, offline renders.
    pub fn offline() -> Output {
        let state = Arc::new(State::default());
        state.open.store(true, Ordering::Relaxed);
        Output { state, thread: None, offline: true }
    }

    /// No output at all (audio off): nothing plays.
    pub fn none() -> Output {
        Output { state: Arc::new(State::default()), thread: None, offline: false }
    }

    /// The default output device, opened (and reopened) on a thread of its
    /// own; `mixer` moves to the device's callback. Without the `device`
    /// feature this is [`Output::none`].
    pub fn device(mixer: Mixer) -> Output {
        #[cfg(feature = "device")]
        {
            let state = Arc::new(State::default());
            let s = state.clone();
            let thread = std::thread::Builder::new()
                .name("audio device".into())
                .spawn(move || device::run(s, mixer))
                .ok();
            Output { state, thread, offline: false }
        }
        #[cfg(not(feature = "device"))]
        {
            drop(mixer);
            Output::none()
        }
    }

    /// Whether sounds play (`pygame.mixer.get_init()`).
    pub fn is_open(&self) -> bool {
        self.state.open.load(Ordering::Relaxed)
    }

    pub fn is_offline(&self) -> bool {
        self.offline
    }

    /// The device's rate (0 while none is open).
    pub fn rate(&self) -> u32 {
        self.state.rate.load(Ordering::Relaxed)
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.state.quit.store(true, Ordering::Relaxed);
        self.state.wake.1.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(feature = "device")]
mod device {
    use super::*;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

    /// Open the default device at the mix rate if it can, else at its own.
    fn open(state: &Arc<State>, mixer: &Arc<Mutex<Mixer>>) -> Result<cpal::Stream, String> {
        let host = cpal::default_host();
        let device = host.default_output_device().ok_or("no output device")?;
        let wanted = crate::decode::MIX_RATE;
        let supported = device.supported_output_configs().map_err(|e| e.to_string())?;
        let mut best: Option<cpal::SupportedStreamConfig> = None;
        for range in supported {
            if range.channels() != 2 || range.sample_format() != cpal::SampleFormat::F32 {
                continue;
            }
            if range.min_sample_rate() <= wanted && wanted <= range.max_sample_rate() {
                best = Some(range.with_sample_rate(wanted));
                break;
            }
        }
        let config = match best {
            Some(c) => c,
            None => device.default_output_config().map_err(|e| e.to_string())?,
        };
        let format = config.sample_format();
        let channels = config.channels() as usize;
        let mut stream_config: cpal::StreamConfig = config.into();
        // ~512 frames, as pygame's buffer, when the device allows it.
        stream_config.buffer_size = cpal::BufferSize::Default;
        let rate = stream_config.sample_rate;
        if let Ok(mut m) = mixer.lock() {
            m.set_rate(rate);
        }
        let lost = state.clone();
        let on_error = move |_e: cpal::Error| {
            lost.lost.store(true, Ordering::Relaxed);
            lost.wake.1.notify_all();
        };
        let mixer = mixer.clone();
        // Scratch for the stereo mix (grown once, on the first callback).
        let mut mix: Vec<f32> = Vec::with_capacity(8192);
        let stream = match format {
            cpal::SampleFormat::F32 => device.build_output_stream(
                stream_config,
                move |data: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    fill(&mixer, &mut mix, channels, data, |s| s);
                },
                on_error,
                None,
            ),
            cpal::SampleFormat::I16 => device.build_output_stream(
                stream_config,
                move |data: &mut [i16], _: &cpal::OutputCallbackInfo| {
                    fill(&mixer, &mut mix, channels, data, |s| (s * 32767.0) as i16);
                },
                on_error,
                None,
            ),
            other => return Err(format!("unsupported sample format {other}")),
        }
        .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        state.rate.store(rate, Ordering::Relaxed);
        Ok(stream)
    }

    /// One callback: mix as stereo, then spread over the device's channels.
    fn fill<T: Copy>(mixer: &Mutex<Mixer>, mix: &mut Vec<f32>, channels: usize, data: &mut [T], conv: impl Fn(f32) -> T) {
        let frames = data.len() / channels.max(1);
        if mix.len() < frames * 2 {
            mix.resize(frames * 2, 0.0);
        }
        let mix = &mut mix[..frames * 2];
        // Never contended in play (the device thread takes it only to set
        // the rate before the stream starts).
        match mixer.try_lock() {
            Ok(mut m) => m.render(mix),
            Err(_) => mix.fill(0.0),
        }
        for (f, out) in data.chunks_mut(channels.max(1)).enumerate() {
            let (l, r) = (mix[2 * f], mix[2 * f + 1]);
            for (c, s) in out.iter_mut().enumerate() {
                *s = conv(match c {
                    0 => l,
                    1 => r,
                    _ => 0.0,
                });
            }
        }
    }

    pub(super) fn run(state: Arc<State>, mixer: Mixer) {
        let mixer = Arc::new(Mutex::new(mixer));
        let mut told = false;
        while !state.quit.load(Ordering::Relaxed) {
            state.lost.store(false, Ordering::Relaxed);
            match open(&state, &mixer) {
                Ok(stream) => {
                    state.open.store(true, Ordering::Relaxed);
                    println!("[Audio] output open at {} Hz", state.rate.load(Ordering::Relaxed));
                    told = false;
                    let (lock, cv) = &state.wake;
                    let mut g = lock.lock().unwrap();
                    while !state.quit.load(Ordering::Relaxed) && !state.lost.load(Ordering::Relaxed) {
                        g = cv.wait_timeout(g, Duration::from_millis(500)).unwrap().0;
                    }
                    drop(g);
                    drop(stream);
                    state.open.store(false, Ordering::Relaxed);
                }
                Err(e) => {
                    state.open.store(false, Ordering::Relaxed);
                    if !told {
                        println!("[Audio] Sound system unavailable ({e}); retrying every {RETRY_SECONDS} s");
                        told = true;
                    }
                    let (lock, cv) = &state.wake;
                    let g = lock.lock().unwrap();
                    let _ = cv.wait_timeout(g, Duration::from_secs_f64(RETRY_SECONDS));
                }
            }
        }
    }
}
