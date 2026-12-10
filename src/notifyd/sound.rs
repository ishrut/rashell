//! Notification sounds: the freedesktop sound theme, decoded (Ogg Vorbis
//! with lewton, WAV with hound) and played on a PipeWire stream of the
//! `Notification` role, on a thread of its own per sound.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

/// Decoded audio: interleaved samples from -1 to 1.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    pub samples: Vec<f32>,
    pub channels: u32,
    pub rate: u32,
}

impl Clip {
    pub fn duration(&self) -> Duration {
        let frames = self.samples.len() as u64 / u64::from(self.channels.max(1));
        Duration::from_millis(frames * 1000 / u64::from(self.rate.max(1)))
    }
}

fn data_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"));
    let system = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    std::iter::once(home).chain(system.split(':').filter(|s| !s.is_empty()).map(PathBuf::from)).collect()
}

/// The themes `theme` inherits from (its `index.theme`).
fn parents(dirs: &[PathBuf], theme: &str) -> Vec<String> {
    dirs.iter()
        .find_map(|d| std::fs::read_to_string(d.join("sounds").join(theme).join("index.theme")).ok())
        .and_then(|text| text.lines().find_map(|l| l.strip_prefix("Inherits=").map(|v| v.split(',').map(|s| s.trim().to_string()).collect())))
        .unwrap_or_default()
}

/// Finds sound `name` in `theme`, its parents, then `freedesktop`.
pub fn find(theme: &str, name: &str) -> Option<PathBuf> {
    find_in(&data_dirs(), theme, name)
}

fn find_in(dirs: &[PathBuf], theme: &str, name: &str) -> Option<PathBuf> {
    let mut themes = vec![theme.to_string()];
    let mut i = 0;
    while i < themes.len() && i < 10 {
        for parent in parents(dirs, &themes[i]) {
            if !themes.contains(&parent) {
                themes.push(parent);
            }
        }
        i += 1;
    }
    if !themes.iter().any(|t| t == "freedesktop") {
        themes.push("freedesktop".into());
    }
    for theme in &themes {
        for dir in dirs {
            for sub in ["stereo", ""] {
                for ext in ["oga", "ogg", "wav"] {
                    let path = dir.join("sounds").join(theme).join(sub).join(format!("{name}.{ext}"));
                    if path.is_file() {
                        return Some(path);
                    }
                }
            }
        }
    }
    None
}

/// Decodes an Ogg Vorbis or WAV file.
pub fn decode(path: &Path) -> Result<Clip, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let is_wav = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav"));
    if is_wav {
        let reader = hound::WavReader::new(std::io::BufReader::new(file)).map_err(|e| e.to_string())?;
        let spec = reader.spec();
        let samples: Vec<f32> = match spec.sample_format {
            hound::SampleFormat::Float => reader.into_samples::<f32>().map_while(Result::ok).collect(),
            hound::SampleFormat::Int => {
                let scale = (1u64 << (spec.bits_per_sample.max(1) - 1)) as f32;
                reader.into_samples::<i32>().map_while(Result::ok).map(|s| s as f32 / scale).collect()
            }
        };
        return Ok(Clip { samples, channels: u32::from(spec.channels), rate: spec.sample_rate });
    }
    let mut reader = lewton::inside_ogg::OggStreamReader::new(std::io::BufReader::new(file)).map_err(|e| e.to_string())?;
    let (channels, rate) = (u32::from(reader.ident_hdr.audio_channels), reader.ident_hdr.audio_sample_rate);
    let mut samples = Vec::new();
    while let Some(packet) = reader.read_dec_packet_itl().map_err(|e| e.to_string())? {
        samples.extend(packet.into_iter().map(|s| f32::from(s) / 32768.0));
    }
    Ok(Clip { samples, channels, rate })
}

/// Plays a sound file without waiting for it.
pub fn play_file(path: PathBuf) {
    let _ = std::thread::Builder::new().name("sound".into()).spawn(move || {
        let result = decode(&path).and_then(|clip| play(&clip));
        if let Err(e) = result {
            crate::core::log::debug!("sound {}: {e}", path.display());
        }
    });
}

/// Plays a clip to the end (blocking).
fn play(clip: &Clip) -> Result<(), String> {
    use pipewire as pw;
    use pw::properties::properties;
    use pw::spa;

    pw::init();
    let main_loop = pw::main_loop::MainLoopRc::new(None).map_err(|e| e.to_string())?;
    let context = pw::context::ContextRc::new(&main_loop, None).map_err(|e| e.to_string())?;
    let core = context.connect_rc(None).map_err(|e| e.to_string())?;
    let channels = clip.channels.max(1);
    let stream = pw::stream::StreamBox::new(
        &core,
        "rashell-notification",
        properties! {
            *pw::keys::MEDIA_TYPE => "Audio",
            *pw::keys::MEDIA_CATEGORY => "Playback",
            *pw::keys::MEDIA_ROLE => "Notification",
            *pw::keys::APP_NAME => "rashell",
        },
    )
    .map_err(|e| e.to_string())?;
    let samples = Rc::new(clip.samples.clone());
    let position = Rc::new(RefCell::new(0usize));
    let done = Rc::new(Cell::new(false));
    let (process_done, stride) = (done.clone(), 4 * channels as usize);
    let _listener = stream
        .add_local_listener_with_user_data(())
        .process(move |stream, _| {
            let Some(mut buffer) = stream.dequeue_buffer() else { return };
            let datas = buffer.datas_mut();
            let Some(data) = datas.first_mut() else { return };
            let mut written = 0;
            if let Some(bytes) = data.data() {
                let mut at = position.borrow_mut();
                let frames = (bytes.len() / stride).min((samples.len() - *at) / channels as usize);
                for (i, sample) in samples[*at..*at + frames * channels as usize].iter().enumerate() {
                    bytes[i * 4..i * 4 + 4].copy_from_slice(&sample.to_le_bytes());
                }
                *at += frames * channels as usize;
                written = frames;
                if *at >= samples.len() {
                    process_done.set(true);
                }
            }
            let chunk = data.chunk_mut();
            *chunk.offset_mut() = 0;
            *chunk.stride_mut() = stride as i32;
            *chunk.size_mut() = (written * stride) as u32;
        })
        .register()
        .map_err(|e| e.to_string())?;

    let mut info = spa::param::audio::AudioInfoRaw::new();
    info.set_format(spa::param::audio::AudioFormat::F32LE);
    info.set_rate(clip.rate);
    info.set_channels(channels);
    let object = spa::pod::Object { type_: spa::utils::SpaTypes::ObjectParamFormat.as_raw(), id: spa::param::ParamType::EnumFormat.as_raw(), properties: info.into() };
    let bytes = spa::pod::serialize::PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &spa::pod::Value::Object(object))
        .map_err(|e| format!("{e:?}"))?
        .0
        .into_inner();
    let mut params = [spa::pod::Pod::from_bytes(&bytes).ok_or("bad format pod")?];
    stream
        .connect(spa::utils::Direction::Output, None, pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS, &mut params)
        .map_err(|e| e.to_string())?;

    // stop once everything was handed over and had time to play out, or
    // after the clip's length plus a margin whatever happens
    let deadline = std::time::Instant::now() + clip.duration() + Duration::from_secs(2);
    let weak = main_loop.downgrade();
    let drained = Cell::new(None::<std::time::Instant>);
    let timer = main_loop.loop_().add_timer(move |_| {
        let now = std::time::Instant::now();
        if done.get() && drained.get().is_none() {
            drained.set(Some(now));
        }
        let played_out = drained.get().is_some_and(|t| now.duration_since(t) > Duration::from_millis(300));
        if (played_out || now > deadline)
            && let Some(main_loop) = weak.upgrade()
        {
            main_loop.quit();
        }
    });
    let tick = Some(Duration::from_millis(50));
    timer.update_timer(tick, tick).into_result().map_err(|e| e.to_string())?;
    main_loop.run();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_sounds_through_inheritance_and_decodes_wav() {
        let dir = std::env::temp_dir().join(format!("rashell-sound-test-{}", std::process::id()));
        let theme = dir.join("sounds/mine");
        let base = dir.join("sounds/freedesktop/stereo");
        std::fs::create_dir_all(&theme).unwrap();
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(theme.join("index.theme"), "[Sound Theme]\nInherits=freedesktop\n").unwrap();
        let wav = base.join("bell.wav");
        let spec = hound::WavSpec { channels: 1, sample_rate: 8000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut writer = hound::WavWriter::create(&wav, spec).unwrap();
        for s in [0i16, 16384, -16384, 0] {
            writer.write_sample(s).unwrap();
        }
        writer.finalize().unwrap();
        let dirs = vec![dir.clone()];
        assert_eq!(find_in(&dirs, "mine", "bell"), Some(wav.clone()));
        assert_eq!(find_in(&dirs, "mine", "nope"), None);
        let clip = decode(&wav).unwrap();
        assert_eq!((clip.channels, clip.rate, clip.samples.len()), (1, 8000, 4));
        assert!((clip.samples[1] - 0.5).abs() < 1e-3);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn decodes_the_installed_theme() {
        // only where the freedesktop sound theme is installed
        if let Some(path) = find("freedesktop", "message-new-instant") {
            let clip = decode(&path).unwrap();
            assert!(clip.rate > 0 && clip.channels > 0 && !clip.samples.is_empty());
            assert!(clip.duration() < Duration::from_secs(10));
        }
    }

    /// Plays the real `message-new-instant`, when the theme is installed:
    /// `cargo test plays_a_sound -- --ignored`.
    #[test]
    #[ignore = "makes a sound"]
    fn plays_a_sound() {
        let path = find("freedesktop", "message-new-instant").expect("no freedesktop sound theme");
        play(&decode(&path).unwrap()).unwrap();
    }
}
