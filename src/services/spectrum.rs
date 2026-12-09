//! The audio spectrum for visualizers: what the default output plays,
//! captured with a PipeWire stream only while a widget asks for it.
//!
//! The capture runs on its own PipeWire loop. A timer takes the latest
//! [`WINDOW`] samples about 30 times a second, applies a Hann window and an
//! FFT, and groups the magnitudes into [`BARS`] log-spaced bands (40 Hz to
//! 16 kHz) scaled from -70 to -10 dB to 0..1, with a fall-off so bars sink
//! smoothly.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;

use pipewire as pw;
use pw::properties::properties;
use pw::spa;
use spa::pod::Pod;

use super::Shared;

pub const BARS: usize = 48;
const WINDOW: usize = 2048;

/// In-place radix-2 FFT of `re` and `im` (their length a power of two).
pub fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let angle = -2.0 * std::f32::consts::PI / len as f32;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (sin, cos) = (angle * k as f32).sin_cos();
                let (a, b) = (start + k, start + k + len / 2);
                let (tr, ti) = (re[b] * cos - im[b] * sin, re[b] * sin + im[b] * cos);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        len <<= 1;
    }
}

/// `BARS` levels (0..1) of mono samples at `rate` Hz.
pub fn bars(samples: &[f32], rate: f32) -> Vec<f32> {
    let n = samples.len();
    let mut re: Vec<f32> = samples
        .iter()
        .enumerate()
        .map(|(i, s)| s * (0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / (n as f32 - 1.0)).cos()))
        .collect();
    let mut im = vec![0.0; n];
    fft(&mut re, &mut im);
    let magnitude = |bin: usize| (re[bin] * re[bin] + im[bin] * im[bin]).sqrt() * 2.0 / n as f32;
    let (low, high) = (40.0f32, 16_000.0f32.min(rate / 2.0));
    (0..BARS)
        .map(|b| {
            let f0 = low * (high / low).powf(b as f32 / BARS as f32);
            let f1 = low * (high / low).powf((b + 1) as f32 / BARS as f32);
            let (k0, k1) = ((f0 * n as f32 / rate) as usize, ((f1 * n as f32 / rate) as usize).max((f0 * n as f32 / rate) as usize + 1));
            let peak = (k0..k1.min(n / 2)).map(magnitude).fold(0.0f32, f32::max);
            let db = 20.0 * peak.max(1e-9).log10();
            ((db + 70.0) / 60.0).clamp(0.0, 1.0)
        })
        .collect()
}

/// Follows the spectrum while `shared` says it is wanted.
pub fn run(shared: Shared) {
    pw::init();
    loop {
        while !shared.lock().spectrum_wanted() {
            std::thread::sleep(Duration::from_millis(250));
        }
        if let Err(e) = capture(&shared) {
            crate::log::debug!("spectrum: {e}");
            std::thread::sleep(Duration::from_secs(2));
        }
        shared.lock().spectrum = Vec::new();
    }
}

fn capture(shared: &Shared) -> Result<(), String> {
    let main_loop = pw::main_loop::MainLoopRc::new(None).map_err(|e| e.to_string())?;
    let context = pw::context::ContextRc::new(&main_loop, None).map_err(|e| e.to_string())?;
    let core = context.connect_rc(None).map_err(|e| e.to_string())?;
    let props = properties! {
        *pw::keys::MEDIA_TYPE => "Audio",
        *pw::keys::MEDIA_CATEGORY => "Capture",
        *pw::keys::MEDIA_ROLE => "Music",
        // what the default output plays, not a microphone
        *pw::keys::STREAM_CAPTURE_SINK => "true",
        *pw::keys::NODE_NAME => "rashell-spectrum",
    };
    let stream = pw::stream::StreamBox::new(&core, "rashell-spectrum", props).map_err(|e| e.to_string())?;
    // mono samples, newest last
    let samples: Rc<RefCell<VecDeque<f32>>> = Rc::new(RefCell::new(VecDeque::with_capacity(WINDOW * 2)));
    let rate = Rc::new(RefCell::new(48_000.0f32));
    let channels = Rc::new(RefCell::new(2u32));
    let (process_samples, format_rate, format_channels, process_channels) = (samples.clone(), rate.clone(), channels.clone(), channels.clone());
    let _listener = stream
        .add_local_listener_with_user_data(spa::param::audio::AudioInfoRaw::new())
        .param_changed(move |_, info, id, param| {
            let Some(param) = param else { return };
            if id != spa::param::ParamType::Format.as_raw() || info.parse(param).is_err() {
                return;
            }
            *format_rate.borrow_mut() = info.rate() as f32;
            *format_channels.borrow_mut() = info.channels().max(1);
        })
        .process(move |stream, _| {
            let Some(mut buffer) = stream.dequeue_buffer() else { return };
            let datas = buffer.datas_mut();
            let Some(data) = datas.first_mut() else { return };
            let size = data.chunk().size() as usize;
            let channels = *process_channels.borrow() as usize;
            let Some(bytes) = data.data() else { return };
            let mut out = process_samples.borrow_mut();
            for frame in bytes[..size.min(bytes.len())].chunks_exact(4 * channels) {
                let mono: f32 = frame.as_chunks::<4>().0.iter().map(|s| f32::from_le_bytes(*s)).sum::<f32>() / channels as f32;
                out.push_back(mono);
            }
            let excess = out.len().saturating_sub(WINDOW);
            out.drain(..excess);
        })
        .register()
        .map_err(|e| e.to_string())?;

    let mut info = spa::param::audio::AudioInfoRaw::new();
    info.set_format(spa::param::audio::AudioFormat::F32LE);
    let object = spa::pod::Object { type_: spa::utils::SpaTypes::ObjectParamFormat.as_raw(), id: spa::param::ParamType::EnumFormat.as_raw(), properties: info.into() };
    let bytes = spa::pod::serialize::PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &spa::pod::Value::Object(object))
        .map_err(|e| format!("{e:?}"))?
        .0
        .into_inner();
    let mut params = [Pod::from_bytes(&bytes).ok_or("bad format pod")?];
    // not RT_PROCESS: the samples are shared with the timer on this thread
    stream
        .connect(spa::utils::Direction::Input, None, pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS, &mut params)
        .map_err(|e| e.to_string())?;

    let (timer_shared, weak_loop) = (shared.clone(), main_loop.downgrade());
    let levels = Rc::new(RefCell::new(vec![0.0f32; BARS]));
    let timer = main_loop.loop_().add_timer(move |_| {
        if !timer_shared.lock().spectrum_wanted() {
            if let Some(main_loop) = weak_loop.upgrade() {
                main_loop.quit();
            }
            return;
        }
        let window: Vec<f32> = samples.borrow().iter().copied().collect();
        if window.len() < WINDOW {
            return;
        }
        let fresh = bars(&window, *rate.borrow());
        let mut levels = levels.borrow_mut();
        for (level, new) in levels.iter_mut().zip(fresh) {
            // rise at once, sink slowly
            *level = if new > *level { new } else { (*level - 0.04).max(new) };
        }
        timer_shared.lock().spectrum = levels.clone();
    });
    let interval = Some(Duration::from_millis(33));
    timer.update_timer(interval, interval).into_result().map_err(|e| e.to_string())?;
    main_loop.run();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_lights_its_band() {
        let rate = 48_000.0;
        let tone: Vec<f32> = (0..WINDOW).map(|i| (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / rate).sin() * 0.5).collect();
        let levels = bars(&tone, rate);
        assert_eq!(levels.len(), BARS);
        let loudest = levels.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
        // 1 kHz on a log scale from 40 Hz to 16 kHz
        let expected = ((1000.0f32 / 40.0).ln() / (16_000.0f32 / 40.0).ln() * BARS as f32) as usize;
        assert!(loudest.abs_diff(expected) <= 1, "{loudest} vs {expected}");
        assert!(bars(&vec![0.0; WINDOW], rate).iter().all(|l| *l == 0.0));
    }

    #[test]
    fn fft_of_an_impulse_is_flat() {
        let (mut re, mut im) = (vec![0.0; 8], vec![0.0; 8]);
        re[0] = 1.0;
        fft(&mut re, &mut im);
        assert!(re.iter().all(|v| (v - 1.0).abs() < 1e-6) && im.iter().all(|v| v.abs() < 1e-6));
    }
}

/// Captures the real output for two seconds and prints the loudest band:
/// `cargo test captures_the_output -- --ignored --nocapture` (play something).
#[cfg(test)]
#[test]
#[ignore = "captures the running PipeWire"]
fn captures_the_output() {
    let shared = Shared::default();
    shared.lock().spectrum_asked = Some(std::time::Instant::now());
    let capture_shared = shared.clone();
    std::thread::spawn(move || run(capture_shared));
    let mut loudest = 0.0f32;
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(100));
        shared.lock().spectrum_asked = Some(std::time::Instant::now());
        loudest = loudest.max(shared.lock().spectrum.iter().copied().fold(0.0, f32::max));
    }
    println!("bars: {}, loudest level {loudest:.2}", shared.lock().spectrum.len());
    assert_eq!(shared.lock().spectrum.len(), BARS);
}
