//! Glyphs in three flavours so any font works: the shell's icon set,
//! chosen with `icons = "ascii" | "unicode" | "nerd"` in its configuration.

use serde::{Deserialize, Serialize};

/// Which glyphs to use. `Nerd` needs a Nerd Font, `Unicode` works with any
/// font covering basic symbols and `Ascii` with every font.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IconSet {
    Ascii,
    #[default]
    Unicode,
    Nerd,
}

/// Glyphs of one [`IconSet`].
#[derive(Debug)]
pub struct Icons {
    pub launcher: &'static str,
    pub music: &'static str,
    pub play: &'static str,
    pub pause: &'static str,
    pub prev: &'static str,
    pub next: &'static str,
    pub bluetooth: &'static str,
    pub ethernet: &'static str,
    pub offline: &'static str,
    pub volume: &'static str,
    pub muted: &'static str,
    pub mic: &'static str,
    pub bell: &'static str,
    pub dnd: &'static str,
    pub clipboard: &'static str,
    pub power: &'static str,
    pub dot: &'static str,
    pub lock: &'static str,
    pub battery: &'static str,
    pub charging: &'static str,
    pub brightness: &'static str,
    pub keyboard: &'static str,
    pub caps_lock: &'static str,
    pub num_lock: &'static str,
    pub power_saver: &'static str,
    pub balanced: &'static str,
    pub performance: &'static str,
    pub coffee: &'static str,
    pub moon: &'static str,
    pub sun: &'static str,
    pub camera: &'static str,
    pub screen: &'static str,
    pub record: &'static str,
    pub timer: &'static str,
    pub vpn: &'static str,
    pub picker: &'static str,
}

const ASCII: Icons = Icons {
    launcher: ">_",
    music: "~",
    play: ">",
    pause: "||",
    prev: "<<",
    next: ">>",
    bluetooth: "BT",
    ethernet: "ETH",
    offline: "x",
    volume: "VOL",
    muted: "MUTE",
    mic: "MIC",
    bell: "!",
    dnd: "z",
    clipboard: "CB",
    power: "(|)",
    dot: "*",
    lock: "#",
    battery: "BAT",
    charging: "+",
    brightness: "BRI",
    keyboard: "KB",
    caps_lock: "CAPS",
    num_lock: "NUM",
    power_saver: "eco",
    balanced: "bal",
    performance: "perf",
    coffee: "C",
    moon: "N",
    sun: "D",
    camera: "CAM",
    screen: "SCR",
    record: "REC",
    timer: "T",
    vpn: "VPN",
    picker: "PICK",
};

const UNICODE: Icons = Icons {
    launcher: "λ",
    music: "♫",
    play: "▶",
    pause: "‖",
    prev: "«",
    next: "»",
    bluetooth: "β",
    ethernet: "⇅",
    offline: "✕",
    volume: "◂)",
    muted: "◂×",
    mic: "◉",
    bell: "✉",
    dnd: "☾",
    clipboard: "▤",
    power: "⌽",
    dot: "●",
    lock: "▣",
    battery: "▮",
    charging: "↯",
    brightness: "☼",
    keyboard: "⌨",
    caps_lock: "⇪",
    num_lock: "⇭",
    power_saver: "♺",
    balanced: "⚖",
    performance: "⚡",
    coffee: "☕",
    moon: "☾",
    sun: "☀",
    camera: "◉",
    screen: "▣",
    record: "●",
    timer: "◷",
    vpn: "⚿",
    picker: "✎",
};

const NERD: Icons = Icons {
    launcher: "\u{f313}",
    music: "\u{f001}",
    play: "\u{f04b}",
    pause: "\u{f04c}",
    prev: "\u{f048}",
    next: "\u{f051}",
    bluetooth: "\u{f293}",
    ethernet: "\u{f0e8}",
    offline: "\u{f00d}",
    volume: "\u{f028}",
    muted: "\u{f026}",
    mic: "\u{f130}",
    bell: "\u{f0f3}",
    dnd: "\u{f1f6}",
    clipboard: "\u{f0ea}",
    power: "\u{f011}",
    dot: "\u{f111}",
    lock: "\u{f023}",
    battery: "\u{f240}",
    charging: "\u{f0e7}",
    brightness: "\u{f185}",
    keyboard: "\u{f11c}",
    caps_lock: "\u{f0632}",
    num_lock: "\u{f03a1}",
    power_saver: "\u{f06c}",
    balanced: "\u{f24e}",
    performance: "\u{f0e7}",
    coffee: "\u{f0f4}",
    moon: "\u{f186}",
    sun: "\u{f185}",
    camera: "\u{f030}",
    screen: "\u{f108}",
    record: "\u{f111}",
    timer: "\u{f017}",
    vpn: "\u{f023}",
    picker: "\u{f1fb}",
};

/// The glyphs of `set`.
pub fn get(set: IconSet) -> &'static Icons {
    match set {
        IconSet::Ascii => &ASCII,
        IconSet::Unicode => &UNICODE,
        IconSet::Nerd => &NERD,
    }
}

/// Signal strength as bars, e.g. `▂▄▆_`.
pub fn signal_bars(set: IconSet, percent: u8) -> String {
    let level = match percent {
        0..=24 => 1,
        25..=49 => 2,
        50..=74 => 3,
        _ => 4,
    };
    let bars: [&str; 4] = match set {
        IconSet::Ascii => [".", "o", "O", "@"],
        _ => ["▂", "▄", "▆", "█"],
    };
    let empty = if set == IconSet::Ascii { " " } else { "_" };
    (0..4).map(|i| if i < level { bars[i] } else { empty }).collect()
}
