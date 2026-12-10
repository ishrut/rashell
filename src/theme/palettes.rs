//! Built-in palettes. A family (`catppuccin`) has dark and light members;
//! naming the family, or any member, lets dark/light mode pick the right
//! one.

/// The colors of a palette, in the order of [`Theme`](crate::core::config::Theme)'s
/// fields: bg, surface, fg, dim, border, accent, red, green, yellow, blue,
/// magenta, cyan.
pub type Colors = [u32; 12];

pub struct Palette {
    pub name: &'static str,
    pub family: &'static str,
    pub dark: bool,
    pub colors: Colors,
}

const fn p(name: &'static str, family: &'static str, dark: bool, colors: Colors) -> Palette {
    Palette { name, family, dark, colors }
}

#[rustfmt::skip]
pub const PALETTES: &[Palette] = &[
    p("gruvbox-dark", "gruvbox", true, [0x1d2021, 0x32302f, 0xebdbb2, 0x928374, 0x504945, 0xfe8019, 0xfb4934, 0xb8bb26, 0xfabd2f, 0x83a598, 0xd3869b, 0x8ec07c]),
    p("gruvbox-light", "gruvbox", false, [0xfbf1c7, 0xebdbb2, 0x3c3836, 0x928374, 0xd5c4a1, 0xaf3a03, 0x9d0006, 0x79740e, 0xb57614, 0x076678, 0x8f3f71, 0x427b58]),
    p("catppuccin-mocha", "catppuccin", true, [0x1e1e2e, 0x313244, 0xcdd6f4, 0x7f849c, 0x45475a, 0xcba6f7, 0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5]),
    p("catppuccin-macchiato", "catppuccin", true, [0x24273a, 0x363a4f, 0xcad3f5, 0x8087a2, 0x494d64, 0xc6a0f6, 0xed8796, 0xa6da95, 0xeed49f, 0x8aadf4, 0xf5bde6, 0x8bd5ca]),
    p("catppuccin-frappe", "catppuccin", true, [0x303446, 0x414559, 0xc6d0f5, 0x838ba7, 0x51576d, 0xca9ee6, 0xe78284, 0xa6d189, 0xe5c890, 0x8caaee, 0xf4b8e4, 0x81c8be]),
    p("catppuccin-latte", "catppuccin", false, [0xeff1f5, 0xccd0da, 0x4c4f69, 0x8c8fa1, 0xbcc0cc, 0x8839ef, 0xd20f39, 0x40a02b, 0xdf8e1d, 0x1e66f5, 0xea76cb, 0x179299]),
    p("nord", "nord", true, [0x2e3440, 0x3b4252, 0xeceff4, 0x616e88, 0x4c566a, 0x88c0d0, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x8fbcbb]),
    p("tokyo-night", "tokyo-night", true, [0x1a1b26, 0x24283b, 0xc0caf5, 0x565f89, 0x414868, 0xbb9af7, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff]),
    p("tokyo-night-storm", "tokyo-night", true, [0x24283b, 0x292e42, 0xc0caf5, 0x565f89, 0x414868, 0xbb9af7, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff]),
    p("tokyo-night-day", "tokyo-night", false, [0xe1e2e7, 0xc4c8da, 0x3760bf, 0x848cb5, 0xa8aecb, 0x9854f1, 0xf52a65, 0x587539, 0x8c6c3e, 0x2e7de9, 0x9854f1, 0x007197]),
    p("rose-pine", "rose-pine", true, [0x191724, 0x1f1d2e, 0xe0def4, 0x6e6a86, 0x403d52, 0xc4a7e7, 0xeb6f92, 0x31748f, 0xf6c177, 0x9ccfd8, 0xc4a7e7, 0xebbcba]),
    p("rose-pine-moon", "rose-pine", true, [0x232136, 0x2a273f, 0xe0def4, 0x6e6a86, 0x44415a, 0xc4a7e7, 0xeb6f92, 0x3e8fb0, 0xf6c177, 0x9ccfd8, 0xc4a7e7, 0xea9a97]),
    p("rose-pine-dawn", "rose-pine", false, [0xfaf4ed, 0xfffaf3, 0x575279, 0x9893a5, 0xdfdad9, 0x907aa9, 0xb4637a, 0x286983, 0xea9d34, 0x56949f, 0x907aa9, 0xd7827e]),
    p("dracula", "dracula", true, [0x282a36, 0x44475a, 0xf8f8f2, 0x6272a4, 0x44475a, 0xbd93f9, 0xff5555, 0x50fa7b, 0xf1fa8c, 0xbd93f9, 0xff79c6, 0x8be9fd]),
    p("kanagawa", "kanagawa", true, [0x1f1f28, 0x2a2a37, 0xdcd7ba, 0x727169, 0x54546d, 0x957fb8, 0xe46876, 0x98bb6c, 0xe6c384, 0x7e9cd8, 0x957fb8, 0x7aa89f]),
    p("kanagawa-dragon", "kanagawa", true, [0x181616, 0x282727, 0xc5c9c5, 0x737c73, 0x393836, 0x8ba4b0, 0xc4746e, 0x87a987, 0xc4b28a, 0x8ba4b0, 0xa292a3, 0x8ea4a2]),
    p("kanagawa-lotus", "kanagawa", false, [0xf2ecbc, 0xe7dba0, 0x545464, 0x8a8980, 0xd5cea3, 0x624c83, 0xc84053, 0x6f894e, 0x77713f, 0x4d699b, 0x624c83, 0x597b75]),
    p("everforest-dark", "everforest", true, [0x2d353b, 0x343f44, 0xd3c6aa, 0x859289, 0x475258, 0xa7c080, 0xe67e80, 0xa7c080, 0xdbbc7f, 0x7fbbb3, 0xd699b6, 0x83c092]),
    p("everforest-light", "everforest", false, [0xfdf6e3, 0xf4f0d9, 0x5c6a72, 0x939f91, 0xe6e2cc, 0x8da101, 0xf85552, 0x8da101, 0xdfa000, 0x3a94c5, 0xdf69ba, 0x35a77c]),
    p("solarized-dark", "solarized", true, [0x002b36, 0x073642, 0x93a1a1, 0x657b83, 0x586e75, 0x268bd2, 0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0xd33682, 0x2aa198]),
    p("solarized-light", "solarized", false, [0xfdf6e3, 0xeee8d5, 0x586e75, 0x839496, 0x93a1a1, 0x268bd2, 0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0xd33682, 0x2aa198]),
    p("one-dark", "one", true, [0x282c34, 0x31353f, 0xabb2bf, 0x5c6370, 0x3e4451, 0x61afef, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2]),
    p("one-light", "one", false, [0xfafafa, 0xf0f0f0, 0x383a42, 0xa0a1a7, 0xd4d4d4, 0x4078f2, 0xe45649, 0x50a14f, 0xc18401, 0x4078f2, 0xa626a4, 0x0184bc]),
];

/// Whether the palette `name` is dark: a member's own mode, a family's
/// dark member when it has one.
pub fn is_dark(name: &str) -> Option<bool> {
    let name = name.trim().to_lowercase().replace([' ', '_'], "-").replace('é', "e");
    PALETTES.iter().find(|p| p.name == name).or_else(|| PALETTES.iter().find(|p| p.family == name)).map(|p| p.dark || PALETTES.iter().any(|q| q.family == name && q.dark))
}

/// The palette named `name` (a member or a family) for dark or light mode:
/// the other member of the family when the named one has the wrong mode,
/// the named one when the family has none.
pub fn find(name: &str, dark: bool) -> Option<&'static Palette> {
    let name = name.trim().to_lowercase().replace([' ', '_'], "-").replace('é', "e");
    let named = PALETTES.iter().find(|p| p.name == name);
    let family = named.map_or(name.as_str(), |p| p.family);
    match named {
        Some(p) if p.dark == dark => Some(p),
        _ => PALETTES.iter().find(|p| p.family == family && p.dark == dark).or(named).or_else(|| PALETTES.iter().find(|p| p.family == family)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_members_and_families() {
        assert_eq!(find("catppuccin", true).unwrap().name, "catppuccin-mocha");
        assert_eq!(find("catppuccin", false).unwrap().name, "catppuccin-latte");
        assert_eq!(find("catppuccin-frappe", true).unwrap().name, "catppuccin-frappe");
        // a dark member asked for light mode gives the family's light member
        assert_eq!(find("catppuccin-frappe", false).unwrap().name, "catppuccin-latte");
        // families without a light member keep their dark one
        assert_eq!(find("nord", false).unwrap().name, "nord");
        assert_eq!(find("Rosé Pine", true).unwrap().name, "rose-pine");
        assert!(find("nope", true).is_none());
        // the default theme is gruvbox dark
        let gruvbox = find("gruvbox", true).unwrap();
        assert_eq!(gruvbox.colors[0], 0x1d2021);
        let mut seen = std::collections::HashSet::new();
        assert!(PALETTES.iter().all(|p| seen.insert(p.name)));
    }
}
