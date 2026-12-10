//! Fetch: a neofetch-style summary of the system, read from `/proc`, `/sys` and `/etc/os-release`.

use super::*;


/// What the fetch tab shows, neofetch style: read once when the tab
/// opens, the changing values on each tick.
#[derive(Default)]
pub(super) struct Fetch {
    /// `ID` of `/etc/os-release`, for the logo.
    os_id: String,
    os: String,
    host: String,
    kernel: String,
    shell: String,
    cpu: String,
    gpu: String,
    /// Seconds.
    uptime: u64,
    /// Used and total bytes.
    memory: (u64, u64),
    swap: (u64, u64),
    read: bool,
}

/// A `KEY=value` of `/etc/os-release`, unquoted.
pub(super) fn os_release(text: &str, key: &str) -> Option<String> {
    let line = text.lines().find(|l| l.split_once('=').is_some_and(|(k, _)| k == key))?;
    Some(line.split_once('=')?.1.trim_matches('"').to_string())
}

pub(super) fn read_file(path: &str) -> String {
    std::fs::read_to_string(path).map(|s| s.trim().to_string()).unwrap_or_default()
}

impl Fetch {
    pub(super) fn sample(&mut self) {
        if !self.read {
            self.read = true;
            let release = read_file("/etc/os-release");
            self.os_id = os_release(&release, "ID").unwrap_or_default();
            let name = os_release(&release, "PRETTY_NAME").or_else(|| os_release(&release, "NAME")).unwrap_or_else(|| "Linux".into());
            self.os = format!("{name} {}", std::env::consts::ARCH);
            // a laptop's model, or a desktop's motherboard
            let product = read_file("/sys/devices/virtual/dmi/id/product_name");
            let board = read_file("/sys/devices/virtual/dmi/id/board_name");
            let vendor = read_file("/sys/devices/virtual/dmi/id/board_vendor");
            let filler = |s: &str| s.is_empty() || s.to_lowercase().contains("to be filled") || s.to_lowercase().contains("default string");
            self.host = if filler(&product) { format!("{vendor} {board}").trim().to_string() } else { product };
            self.kernel = format!("Linux {}", read_file("/proc/sys/kernel/osrelease"));
            self.shell = std::env::var("SHELL").ok().and_then(|s| s.rsplit('/').next().map(String::from)).unwrap_or_default();
            let cpuinfo = read_file("/proc/cpuinfo");
            let model = cpuinfo.lines().find(|l| l.starts_with("model name")).and_then(|l| l.split_once(':')).map(|(_, m)| m.trim().to_string()).unwrap_or_default();
            let threads = cpuinfo.lines().filter(|l| l.starts_with("processor")).count();
            let mhz: f64 = read_file("/sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq").parse::<f64>().unwrap_or(0.0) / 1000.0;
            // an APU names its graphics after `w/`
            let (cpu, integrated) = match model.split_once(" w/ ") {
                Some((cpu, gpu)) => (cpu.to_string(), Some(gpu.to_string())),
                None => (model.clone(), None),
            };
            let clock = if mhz > 0.0 { format!(" @ {:.2} GHz", mhz / 1000.0) } else { String::new() };
            self.cpu = format!("{cpu} ({threads}){clock}");
            self.gpu = gpu_name(integrated);
        }
        self.uptime = read_file("/proc/uptime").split('.').next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let meminfo = read_file("/proc/meminfo");
        let field = |name: &str| meminfo.lines().find(|l| l.starts_with(name)).and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok()).unwrap_or(0) * 1024;
        self.memory = (field("MemTotal:").saturating_sub(field("MemAvailable:")), field("MemTotal:"));
        self.swap = (field("SwapTotal:").saturating_sub(field("SwapFree:")), field("SwapTotal:"));
    }
}

/// The graphics card: the name an APU gives, else its driver, with its
/// video memory.
pub(super) fn gpu_name(integrated: Option<String>) -> String {
    for card in 0..8 {
        let dir = format!("/sys/class/drm/card{card}/device");
        let Ok(driver) = std::fs::read_link(format!("{dir}/driver")) else { continue };
        let driver = driver.file_name().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        let vram = read_file(&format!("{dir}/mem_info_vram_total")).parse::<u64>().ok().filter(|v| *v > 0).map(|v| format!(", {}", bytes(v))).unwrap_or_default();
        return match &integrated {
            Some(name) => format!("{name} ({driver}{vram})"),
            None => format!("{driver}{vram}"),
        };
    }
    integrated.unwrap_or_default()
}

pub(super) fn bytes(n: u64) -> String {
    let gib = n as f64 / (1024.0 * 1024.0 * 1024.0);
    if gib >= 1.0 { format!("{gib:.1}G") } else { format!("{:.0}M", n as f64 / (1024.0 * 1024.0)) }
}

/// A distribution's logo: its lines and their two colors (neofetch's small
/// logos). Tux for the others.
pub(super) fn logo(os_id: &str) -> (&'static [&'static str], bool) {
    const NIXOS: [&str; 7] = ["  \\\\  \\\\ //", " ==\\\\__\\\\/ //", "   //   \\\\//", "==//     //==", " //\\\\___//", "// /\\\\  \\\\==", "  // \\\\  \\\\"];
    const TUX: [&str; 7] = ["    ___", "   (.. |", "   (<> |", "  / __  \\", " ( /  \\ /|", "_/\\ __)/_)", "\\/-____\\/"];
    if os_id == "nixos" { (&NIXOS, true) } else { (&TUX, false) }
}

impl ControlCenter {
    /// neofetch: the distribution's logo beside `user@host` and the facts,
    /// with the theme's colors below.
    pub(super) fn draw_fetch(&self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let f = &self.fetch;
        let (lines, nixos) = logo(&f.os_id);
        let logo_w = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as u16;
        // the logo beside the facts when both fit, else the facts alone
        let beside = area.width >= logo_w + 34;
        let top = 3;
        if beside {
            for (i, line) in lines.iter().enumerate() {
                let y = top + i as u16;
                if y >= area.height {
                    break;
                }
                // neofetch draws NixOS in two blues, alternating lambdas
                let spans: Vec<Span> = if nixos {
                    line.chars().map(|c| Span::styled(c.to_string(), Style::new().fg(if c == '/' { theme.blue } else { theme.cyan }).add_modifier(Modifier::BOLD))).collect()
                } else {
                    vec![Span::styled(line.to_string(), Style::new().fg(theme.fg).add_modifier(Modifier::BOLD))]
                };
                buf.set_line(2, y, &Line::from(spans), area.width.saturating_sub(2));
            }
        }
        let x = if beside { logo_w + 5 } else { 1 };
        let w = area.width.saturating_sub(x);
        let shell = ctx.state::<Shell>();
        let who = shell.map(|s| format!("{}@{}", s.user, s.host)).unwrap_or_default();
        let wm = ctx.state::<Compositor>().map(|c| c.name.clone()).unwrap_or_default();
        let resolution = ctx.state::<Outputs>().map(|o| o.0.iter().map(|o| format!("{}x{}", o.width, o.height)).collect::<Vec<_>>().join(", ")).unwrap_or_default();
        let percent = |(used, total): (u64, u64)| (used * 100).checked_div(total).unwrap_or(0);
        let rows: Vec<(&str, String)> = vec![
            ("OS", f.os.clone()),
            ("Host", f.host.clone()),
            ("Kernel", f.kernel.clone()),
            ("Uptime", duration(f.uptime)),
            ("Shell", f.shell.clone()),
            ("WM", wm),
            ("Resolution", resolution),
            ("CPU", f.cpu.clone()),
            ("GPU", f.gpu.clone()),
            ("Memory", format!("{} / {} ({}%)", bytes(f.memory.0), bytes(f.memory.1), percent(f.memory))),
            ("Swap", if f.swap.1 > 0 { format!("{} / {} ({}%)", bytes(f.swap.0), bytes(f.swap.1), percent(f.swap)) } else { String::new() }),
        ];
        let mut y = top;
        if y < area.height {
            buf.set_stringn(x, y, &who, w as usize, Style::new().fg(theme.accent).add_modifier(Modifier::BOLD));
            y += 1;
        }
        if y < area.height {
            buf.set_stringn(x, y, "─".repeat(who.chars().count()), w as usize, Style::new().fg(theme.border));
            y += 1;
        }
        for (label, value) in rows.into_iter().filter(|(_, v)| !v.is_empty()) {
            if y >= area.height {
                return;
            }
            let line = Line::from(vec![Span::styled(format!("{label}: "), Style::new().fg(theme.accent).add_modifier(Modifier::BOLD)), ui.text(ellipsize(&value, (w as usize).saturating_sub(label.len() + 2)))]);
            buf.set_line(x, y, &line, w);
            y += 1;
        }
        // the palette, as neofetch ends
        y += 1;
        for (row, colors) in [[theme.bg, theme.red, theme.green, theme.yellow, theme.blue, theme.magenta, theme.cyan, theme.fg], [theme.surface, theme.accent, theme.border, theme.dim, theme.blue, theme.magenta, theme.cyan, theme.fg]].iter().enumerate() {
            let y = y + row as u16;
            if y >= area.height {
                return;
            }
            for (i, color) in colors.iter().enumerate() {
                let cx = x + i as u16 * 3;
                if cx + 3 > area.width {
                    break;
                }
                buf.set_string(cx, y, "   ", Style::new().bg(*color));
            }
        }
    }
}
