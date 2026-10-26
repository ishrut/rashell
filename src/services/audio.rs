//! PipeWire volume through `wpctl`.

use std::time::Duration;

use super::{Kick, Shared};
use crate::ui::output;

const SINK: &str = "@DEFAULT_AUDIO_SINK@";
const SOURCE: &str = "@DEFAULT_AUDIO_SOURCE@";

#[derive(Debug, Clone, Default)]
pub struct Audio {
    pub available: bool,
    pub volume: f32,
    pub muted: bool,
    pub mic: Option<(f32, bool)>,
    pub sinks: Vec<Sink>,
}

#[derive(Debug, Clone)]
pub struct Sink {
    pub id: u32,
    pub name: String,
    pub default: bool,
}

pub fn run(shared: Shared, kick: Kick) {
    loop {
        let audio = read();
        shared.lock().audio = audio;
        kick.wait(Duration::from_secs(1));
    }
}

fn read() -> Audio {
    let Some((volume, muted)) = get_volume(SINK) else { return Audio::default() };
    Audio { available: true, volume, muted, mic: get_volume(SOURCE), sinks: sinks() }
}

/// Parses `Volume: 0.40 [MUTED]`.
fn get_volume(node: &str) -> Option<(f32, bool)> {
    let text = output("wpctl", &["get-volume", node])?;
    let volume = text.split_whitespace().nth(1)?.parse().ok()?;
    Some((volume, text.contains("MUTED")))
}

/// Parses the sinks of the `Audio` section of `wpctl status`:
/// ` │  *   75. Dummy Output    [vol: 0.95 MUTED]`
fn sinks() -> Vec<Sink> {
    let Some(text) = output("wpctl", &["status"]) else { return Vec::new() };
    let mut list = Vec::new();
    let mut in_audio = false;
    let mut in_sinks = false;
    for line in text.lines() {
        if !line.starts_with(' ') {
            in_audio = line.trim() == "Audio";
            in_sinks = false;
            continue;
        }
        let entry = line.trim_start_matches([' ', '│', '├', '└', '─']).trim();
        if entry.ends_with(':') {
            in_sinks = in_audio && entry == "Sinks:";
            continue;
        }
        if !in_sinks || entry.is_empty() {
            continue;
        }
        let default = entry.starts_with('*');
        let entry = entry.trim_start_matches('*').trim();
        let Some((id, rest)) = entry.split_once(". ") else { continue };
        let Ok(id) = id.parse() else { continue };
        let name = rest.split(" [vol:").next().unwrap_or(rest).trim().to_string();
        list.push(Sink { id, name, default });
    }
    list
}

/// Changes the volume by `percent`, capped at 150%.
pub fn change_volume(percent: i32) {
    let step = format!("{}%{}", percent.abs(), if percent < 0 { "-" } else { "+" });
    output("wpctl", &["set-volume", "-l", "1.5", SINK, &step]);
}

pub fn toggle_mute() {
    output("wpctl", &["set-mute", SINK, "toggle"]);
}

pub fn toggle_mic_mute() {
    output("wpctl", &["set-mute", SOURCE, "toggle"]);
}

pub fn set_default_sink(id: u32) {
    output("wpctl", &["set-default", &id.to_string()]);
}
