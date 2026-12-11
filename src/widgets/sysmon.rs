//! System monitor in the spirit of `bottom`: in the bar a compact line of
//! CPU, memory, GPU and temperature; a click opens a dashboard of panels:
//! CPU (a chart and every core), memory (RAM, swap and VRAM), the GPU,
//! temperatures, network, disks and the busiest processes. The desktop
//! surface shows the same dashboard.
//!
//! Everything is read from `/proc` and `/sys`; the GPU from amdgpu's sysfs
//! files (other GPUs leave their panel empty). Processes are only read
//! while the dashboard is open.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use crate::widgets::kit::prelude::*;
use ratatui::layout::{Constraint, Layout};
use ratatui::symbols::Marker;
use ratatui::widgets::{Axis, Block, BorderType, Chart, Dataset, GraphType, Widget};

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "sysmon",
    surfaces: &["bar", "popup", "desktop"],
    launcher: None,
    params: r#"
interval = 2                              # seconds between samples in the bar (1 while open)
bar = ["cpu", "mem", "gpu", "temp"]       # also "net"
width = 112                               # the dashboard, in cells
height = 38
"#,
};

/// Samples kept for the charts.
const HISTORY: usize = 120;
/// Processes listed.
const PROCESSES: usize = 32;
/// Clock ticks per second of `/proc` times (`USER_HZ`, 100 on Linux).
const TICKS: f64 = 100.0;
/// Page size, for `/proc/<pid>/statm`.
const PAGE: u64 = 4096;

#[derive(Deserialize)]
#[serde(default)]
struct Params {
    interval: u64,
    bar: Vec<String>,
    width: u16,
    height: u16,
}

impl Default for Params {
    fn default() -> Self {
        Self { interval: 2, bar: vec!["cpu".into(), "mem".into(), "gpu".into(), "temp".into()], width: 112, height: 38 }
    }
}

/// The graphics card (amdgpu).
#[derive(Debug, Clone, Default, PartialEq)]
struct Gpu {
    busy: f32,
    /// Used and total bytes.
    vram: (u64, u64),
    gtt: (u64, u64),
    /// MHz, watts, °C.
    clock: Option<u32>,
    power: Option<f32>,
    temp: Option<f32>,
}

/// One reading of the system.
#[derive(Debug, Clone, Default, PartialEq)]
struct Sample {
    /// Percentages of all CPUs, and of each core.
    cpu: Option<f32>,
    cores: Vec<f32>,
    /// Used and total bytes.
    mem: Option<(u64, u64)>,
    swap: Option<(u64, u64)>,
    gpu: Option<Gpu>,
    /// The CPU's temperature, °C.
    temp: Option<f32>,
    /// Bytes per second.
    rx: Option<f64>,
    tx: Option<f64>,
}

/// A temperature sensor: `cpu Tctl`, and °C.
type Sensor = (String, f32);

/// A process: pid, name, CPU percent (of one core), resident bytes.
#[derive(Debug, Clone, PartialEq)]
struct Process {
    pid: u32,
    name: String,
    cpu: f32,
    rss: u64,
}

/// Counters to compute rates between samples.
#[derive(Default)]
struct Counters {
    /// `(busy, total)` jiffies of all CPUs, then of each.
    cpu: Vec<(u64, u64)>,
    net: Option<(u64, u64, Instant)>,
    /// Sectors read and written per disk.
    disks: HashMap<String, (u64, u64)>,
    disks_at: Option<Instant>,
    /// CPU ticks per process.
    procs: HashMap<u32, u64>,
    procs_at: Option<Instant>,
}

fn read(path: &str) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// `(busy, total)` jiffies of the `cpu` line and each `cpuN` line.
fn cpu_times(stat: &str) -> Vec<(u64, u64)> {
    stat.lines()
        .take_while(|l| l.starts_with("cpu"))
        .filter_map(|line| {
            let fields: Vec<u64> = line.split_whitespace().skip(1).filter_map(|f| f.parse().ok()).collect();
            let total: u64 = fields.iter().sum();
            // idle + iowait
            let idle = fields.get(3)? + fields.get(4).copied().unwrap_or(0);
            Some((total - idle, total))
        })
        .collect()
}

/// A `/proc/meminfo` field, in bytes.
fn meminfo_field(meminfo: &str, name: &str) -> Option<u64> {
    meminfo.lines().find(|l| l.starts_with(name)).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<u64>().ok()).map(|kb| kb * 1024)
}

/// Used and total bytes.
type Usage = Option<(u64, u64)>;

/// `(used, total)` bytes of memory and of swap.
fn memory(meminfo: &str) -> (Usage, Usage) {
    let field = |name| meminfo_field(meminfo, name);
    let mem = field("MemTotal:").zip(field("MemAvailable:")).map(|(total, free)| (total.saturating_sub(free), total));
    let swap = field("SwapTotal:").zip(field("SwapFree:")).filter(|(total, _)| *total > 0).map(|(total, free)| (total.saturating_sub(free), total));
    (mem, swap)
}

/// Received and sent bytes of every interface but loopback.
fn net_bytes(dev: &str) -> Option<(u64, u64)> {
    let mut sum = (0, 0);
    for line in dev.lines().skip(2) {
        let (name, rest) = line.split_once(':')?;
        if name.trim() == "lo" {
            continue;
        }
        let fields: Vec<u64> = rest.split_whitespace().filter_map(|f| f.parse().ok()).collect();
        sum.0 += fields.first().copied().unwrap_or(0);
        sum.1 += fields.get(8).copied().unwrap_or(0);
    }
    Some(sum)
}

/// Whether a block device is a whole disk (not a partition or a loop).
fn whole_disk(name: &str) -> bool {
    let digits_after = |prefix: &str| name.strip_prefix(prefix).is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit()));
    let letters_after = |prefix: &str| name.strip_prefix(prefix).is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_lowercase()));
    (name.starts_with("nvme") && name.contains('n') && !name.contains('p') && name.rsplit('n').next().is_some_and(|r| r.chars().all(|c| c.is_ascii_digit())))
        || letters_after("sd")
        || letters_after("vd")
        || digits_after("mmcblk")
}

/// Sectors read and written per whole disk.
fn disk_sectors(diskstats: &str) -> Vec<(String, u64, u64)> {
    diskstats
        .lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            let name = *f.get(2)?;
            whole_disk(name).then(|| Some((name.to_string(), f.get(5)?.parse().ok()?, f.get(9)?.parse().ok()?)))?
        })
        .collect()
}

/// A short name for a hwmon chip.
fn chip_name(name: &str) -> &str {
    match name {
        "k10temp" | "coretemp" | "zenpower" | "cpu_thermal" => "cpu",
        "amdgpu" | "radeon" | "nouveau" => "gpu",
        "gigabyte_wmi" | "asus_wmi_sensors" | "nct6775" | "it87" => "board",
        "acpitz" => "acpi",
        n if n.starts_with("nvme") => "nvme",
        n if n.starts_with("r8169") || n.starts_with("igb") || n.starts_with("e1000") => "eth",
        n if n.starts_with("iwlwifi") || n.starts_with("mt7") => "wifi",
        n => n,
    }
}

/// Every temperature sensor, and the CPU's.
fn sensors() -> (Vec<Sensor>, Option<f32>) {
    let mut list = Vec::new();
    let mut cpu = None;
    let Ok(entries) = std::fs::read_dir("/sys/class/hwmon") else { return (list, None) };
    let mut dirs: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    dirs.sort();
    for dir in dirs {
        let chip = std::fs::read_to_string(dir.join("name")).unwrap_or_default();
        let chip = chip_name(chip.trim()).to_string();
        let Ok(files) = std::fs::read_dir(&dir) else { continue };
        let mut inputs: Vec<String> = files.flatten().map(|f| f.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("temp") && n.ends_with("_input")).collect();
        inputs.sort_by_key(|n| n.trim_start_matches("temp").trim_end_matches("_input").parse::<u32>().unwrap_or(0));
        for input in inputs {
            let Some(milli) = std::fs::read_to_string(dir.join(&input)).ok().and_then(|v| v.trim().parse::<f32>().ok()) else { continue };
            let base = input.trim_end_matches("_input");
            let label = std::fs::read_to_string(dir.join(format!("{base}_label"))).map(|l| l.trim().to_string()).unwrap_or_else(|_| base.to_string());
            let celsius = milli / 1000.0;
            if chip == "cpu" && cpu.is_none() {
                cpu = Some(celsius);
            }
            list.push((format!("{chip} {label}"), celsius));
        }
    }
    (list, cpu)
}

/// The first amdgpu card.
fn gpu() -> Option<Gpu> {
    for card in 0..8 {
        let dir = format!("/sys/class/drm/card{card}/device");
        let Some(busy) = read(&format!("{dir}/gpu_busy_percent")).and_then(|v| v.trim().parse().ok()) else { continue };
        let number = |file: &str| read(&format!("{dir}/{file}")).and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0);
        let clock = read(&format!("{dir}/pp_dpm_sclk")).and_then(|s| {
            let line = s.lines().find(|l| l.trim_end().ends_with('*'))?.to_string();
            line.split_whitespace().nth(1)?.trim_end_matches("Mhz").trim_end_matches("MHz").parse().ok()
        });
        // the card's hwmon: power in µW, temperature in m°C
        let hwmon = std::fs::read_dir(format!("{dir}/hwmon")).ok().and_then(|mut d| d.next()?.ok()).map(|e| e.path());
        let hw = |file: &str| hwmon.as_ref().and_then(|h| std::fs::read_to_string(h.join(file)).ok()).and_then(|v| v.trim().parse::<f32>().ok());
        return Some(Gpu {
            busy,
            vram: (number("mem_info_vram_used"), number("mem_info_vram_total")),
            gtt: (number("mem_info_gtt_used"), number("mem_info_gtt_total")),
            clock,
            power: hw("power1_average").or_else(|| hw("power1_input")).map(|uw| uw / 1_000_000.0),
            temp: hw("temp1_input").map(|m| m / 1000.0),
        });
    }
    None
}

/// The processes and their CPU ticks so far.
fn processes() -> Vec<(u32, String, u64, u64)> {
    let Ok(entries) = std::fs::read_dir("/proc") else { return Vec::new() };
    entries
        .flatten()
        .filter_map(|e| {
            let pid: u32 = e.file_name().to_str()?.parse().ok()?;
            let stat = read(&format!("/proc/{pid}/stat"))?;
            let (name, rest) = stat.split_once(" (")?.1.rsplit_once(") ")?;
            let fields: Vec<&str> = rest.split_whitespace().collect();
            // utime and stime are fields 14 and 15, the 12th and 13th after the name
            let ticks = fields.get(11)?.parse::<u64>().ok()? + fields.get(12)?.parse::<u64>().ok()?;
            let rss = read(&format!("/proc/{pid}/statm")).and_then(|s| s.split_whitespace().nth(1)?.parse::<u64>().ok()).unwrap_or(0) * PAGE;
            Some((pid, name.to_string(), ticks, rss))
        })
        .collect()
}

impl Counters {
    fn sample(&mut self) -> Sample {
        let mut sample = Sample::default();
        let times = read("/proc/stat").as_deref().map(cpu_times).unwrap_or_default();
        if times.len() == self.cpu.len() {
            let percent = |(b1, t1): (u64, u64), (b0, t0): (u64, u64)| if t1 > t0 { (b1 - b0.min(b1)) as f32 * 100.0 / (t1 - t0) as f32 } else { 0.0 };
            let mut all = times.iter().zip(&self.cpu).map(|(now, then)| percent(*now, *then));
            sample.cpu = all.next();
            sample.cores = all.collect();
        }
        self.cpu = times;
        (sample.mem, sample.swap) = read("/proc/meminfo").as_deref().map(memory).unwrap_or_default();
        if let Some((rx, tx)) = read("/proc/net/dev").as_deref().and_then(net_bytes) {
            let now = Instant::now();
            if let Some((rx0, tx0, then)) = self.net {
                let secs = now.duration_since(then).as_secs_f64().max(0.001);
                sample.rx = Some(rx.saturating_sub(rx0) as f64 / secs);
                sample.tx = Some(tx.saturating_sub(tx0) as f64 / secs);
            }
            self.net = Some((rx, tx, now));
        }
        sample.temp = sensors().1;
        sample.gpu = gpu();
        sample
    }

    /// Read and write bytes per second of each disk.
    fn disks(&mut self) -> Vec<(String, f64, f64)> {
        let now = Instant::now();
        let secs = self.disks_at.map(|t| now.duration_since(t).as_secs_f64().max(0.001));
        self.disks_at = Some(now);
        let mut rates = Vec::new();
        for (name, read, written) in read("/proc/diskstats").as_deref().map(disk_sectors).unwrap_or_default() {
            if let (Some(secs), Some((r0, w0))) = (secs, self.disks.get(&name)) {
                rates.push((name.clone(), read.saturating_sub(*r0) as f64 * 512.0 / secs, written.saturating_sub(*w0) as f64 * 512.0 / secs));
            }
            self.disks.insert(name, (read, written));
        }
        rates
    }

    /// The busiest processes.
    fn processes(&mut self) -> Vec<Process> {
        let now = Instant::now();
        let secs = self.procs_at.map(|t| now.duration_since(t).as_secs_f64().max(0.001));
        self.procs_at = Some(now);
        let mut list = Vec::new();
        let mut ticks = HashMap::new();
        for (pid, name, total, rss) in processes() {
            let cpu = match (secs, self.procs.get(&pid)) {
                (Some(secs), Some(before)) => (total.saturating_sub(*before) as f64 / TICKS / secs * 100.0) as f32,
                _ => 0.0,
            };
            ticks.insert(pid, total);
            list.push(Process { pid, name, cpu, rss });
        }
        self.procs = ticks;
        list.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(b.rss.cmp(&a.rss)));
        list.truncate(PROCESSES);
        list
    }
}

/// `1.2M`-style byte counts.
fn bytes(n: f64) -> String {
    const UNITS: [&str; 5] = ["B", "K", "M", "G", "T"];
    let mut n = n;
    let mut unit = 0;
    while n >= 1024.0 && unit < UNITS.len() - 1 {
        n /= 1024.0;
        unit += 1;
    }
    if unit == 0 { format!("{n:.0}{}", UNITS[unit]) } else { format!("{n:.1}{}", UNITS[unit]) }
}

fn percent_of((used, total): (u64, u64)) -> f32 {
    used as f32 * 100.0 / total.max(1) as f32
}

/// Green, yellow or red for a percentage.
fn heat(theme: &Theme, percent: f32) -> Color {
    match percent {
        p if p >= 85.0 => theme.red,
        p if p >= 60.0 => theme.yellow,
        _ => theme.green,
    }
}

/// A temperature as a percentage of how worrying it is (30 °C to 90 °C).
fn temp_heat(celsius: f32) -> f32 {
    (celsius - 30.0) * 100.0 / 60.0
}

/// A bar of `width` cells, `percent` full: the filled part and the rest.
fn meter(percent: f32, width: usize) -> (String, String) {
    let filled = ((percent.clamp(0.0, 100.0) / 100.0) * width as f32).round() as usize;
    ("━".repeat(filled), "─".repeat(width.saturating_sub(filled)))
}

/// A meter's spans: the filled part in `color`, the rest in the border color.
fn meter_spans(percent: f32, width: usize, color: Color, theme: &Theme) -> [Span<'static>; 2] {
    let (filled, rest) = meter(percent, width);
    [Span::styled(filled, Style::new().fg(color)), Span::styled(rest, Style::new().fg(theme.border))]
}

/// A bordered panel with a title, bottom style; returns its inside.
fn panel(buf: &mut Buffer, area: Rect, title: &str, detail: &str, theme: &Theme) -> Rect {
    if area.width < 2 || area.height < 2 {
        return Rect::default();
    }
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(theme.border))
        .title(Line::from(vec![Span::styled(format!(" {title} "), Style::new().fg(theme.accent).add_modifier(Modifier::BOLD)), Span::styled(detail.to_string(), theme.dimmed())]));
    let inner = block.inner(area);
    block.render(area, buf);
    inner
}

/// A braille line chart of series `(color, values)` scaled to `max`, newest
/// on the right, with the y-axis labels.
fn chart(buf: &mut Buffer, area: Rect, series: &[(Color, Vec<f64>)], max: f64, labels: [String; 2], theme: &Theme) {
    if area.width < 4 || area.height < 2 {
        return;
    }
    let points: Vec<Vec<(f64, f64)>> = series
        .iter()
        .map(|(_, values)| {
            let skip = values.len().saturating_sub(HISTORY);
            let offset = HISTORY.saturating_sub(values.len()) as f64;
            values.iter().skip(skip).enumerate().map(|(i, v)| (offset + i as f64, v.min(max))).collect()
        })
        .collect();
    let datasets = series.iter().zip(&points).map(|((color, _), points)| Dataset::default().marker(Marker::Braille).graph_type(GraphType::Line).style(Style::new().fg(*color)).data(points)).collect();
    let [low, high] = labels;
    Chart::new(datasets)
        .style(Style::new().bg(theme.bg))
        .x_axis(Axis::default().bounds([0.0, (HISTORY - 1) as f64]))
        .y_axis(Axis::default().bounds([0.0, max]).style(Style::new().fg(theme.border)).labels([Span::styled(low, theme.dimmed()), Span::styled(high, theme.dimmed())]))
        .render(area, buf);
}

pub struct Sysmon {
    params: Params,
    counters: Counters,
    current: Sample,
    history: VecDeque<Sample>,
    sensors: Vec<Sensor>,
    disks: Vec<(String, f64, f64)>,
    processes: Vec<Process>,
    /// Timer ticks, a second apart.
    ticks: u64,
    cpu_name: String,
}

impl Sysmon {
    fn tick(&mut self, open: bool) {
        self.current = self.counters.sample();
        if self.history.len() >= HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(self.current.clone());
        if open {
            self.sensors = sensors().0;
            self.disks = self.counters.disks();
            self.processes = self.counters.processes();
        }
    }

    fn bar_spans(&self, theme: &Theme) -> Vec<Span<'static>> {
        let s = &self.current;
        let icons = theme.icons();
        let mut spans = vec![Span::raw(" ")];
        for item in &self.params.bar {
            let (icon, value, color) = match item.as_str() {
                "cpu" => (icons.cpu, s.cpu.map(|v| format!("{v:>2.0}%")), heat(theme, s.cpu.unwrap_or(0.0))),
                "mem" => (icons.memory, s.mem.map(|m| format!("{:>2.0}%", percent_of(m))), heat(theme, s.mem.map_or(0.0, percent_of))),
                "gpu" => (icons.gpu, s.gpu.as_ref().map(|g| format!("{:>2.0}%", g.busy)), heat(theme, s.gpu.as_ref().map_or(0.0, |g| g.busy))),
                "temp" => (icons.temperature, s.temp.map(|v| format!("{v:.0}°")), heat(theme, s.temp.map_or(0.0, temp_heat))),
                "net" => ("", s.rx.zip(s.tx).map(|(r, t)| format!("↓{} ↑{}", bytes(r), bytes(t))), theme.cyan),
                _ => continue,
            };
            let Some(value) = value else { continue };
            // the icon takes the value's color: green, yellow, red
            if !icon.is_empty() {
                spans.push(Span::styled(format!("{icon} "), Style::new().fg(color)));
            }
            spans.push(Span::styled(format!("{value} "), Style::new().fg(color)));
        }
        spans
    }

    fn series(&self, f: impl Fn(&Sample) -> Option<f64>) -> Vec<f64> {
        self.history.iter().map(|s| f(s).unwrap_or(0.0)).collect()
    }

    /// The dashboard, for the popup and the desktop.
    fn dashboard(&self, buf: &mut Buffer, theme: &Theme) {
        let area = buf.area;
        if area.is_empty() {
            return;
        }
        // opaque, over whatever is behind the popup
        buf.set_style(area, Style::new().bg(theme.bg).fg(theme.fg));
        let [top, middle, bottom] = Layout::vertical([Constraint::Percentage(32), Constraint::Percentage(32), Constraint::Fill(1)]).areas(area);
        let [cpu_chart, cores] = Layout::horizontal([Constraint::Fill(1), Constraint::Length(34)]).areas(top);
        let [memory, gpu, temps] = Layout::horizontal([Constraint::Fill(1), Constraint::Length(30), Constraint::Length(30)]).areas(middle);
        let [network, disks, procs] = Layout::horizontal([Constraint::Fill(1), Constraint::Length(30), Constraint::Percentage(42)]).areas(bottom);
        self.cpu(buf, cpu_chart, cores, theme);
        self.memory(buf, memory, theme);
        self.gpu(buf, gpu, theme);
        self.temperatures(buf, temps, theme);
        self.network(buf, network, theme);
        self.disks(buf, disks, theme);
        self.processes(buf, procs, theme);
    }

    fn cpu(&self, buf: &mut Buffer, chart_area: Rect, cores_area: Rect, theme: &Theme) {
        let s = &self.current;
        let avg = s.cpu.unwrap_or(0.0);
        let inner = panel(buf, chart_area, "CPU", &format!("{avg:.0}% · {} ", self.cpu_name), theme);
        chart(buf, inner, &[(theme.accent, self.series(|x| x.cpu.map(f64::from)))], 100.0, ["0%".into(), "100%".into()], theme);

        let load = read("/proc/loadavg").and_then(|l| l.split_whitespace().next().map(String::from)).unwrap_or_default();
        let inner = panel(buf, cores_area, "cores", &format!("load {load} "), theme);
        if inner.is_empty() {
            return;
        }
        // two columns of cores
        let rows = s.cores.len().div_ceil(2).max(1);
        let column_w = inner.width / 2;
        for (i, percent) in s.cores.iter().enumerate() {
            let (col, row) = ((i / rows) as u16, (i % rows) as u16);
            if row >= inner.height {
                continue;
            }
            let (x, y) = (inner.x + col * column_w, inner.y + row);
            let bar_w = (column_w as usize).saturating_sub(9);
            let mut spans = vec![Span::styled(format!("{i:>2} "), theme.dimmed())];
            spans.extend(meter_spans(*percent, bar_w, heat(theme, *percent), theme));
            spans.push(Span::styled(format!("{percent:>4.0}%"), theme.text()));
            let line = Line::from(spans);
            buf.set_line(x, y, &line, column_w.min(inner.right().saturating_sub(x)));
        }
    }

    fn memory(&self, buf: &mut Buffer, area: Rect, theme: &Theme) {
        let s = &self.current;
        let gb = |(used, _): (u64, u64)| bytes(used as f64);
        let mut legend = vec![];
        let mut series = vec![];
        if let Some(mem) = s.mem {
            legend.push(Span::styled(format!("RAM {:.0}% {} ", percent_of(mem), gb(mem)), Style::new().fg(theme.magenta)));
            series.push((theme.magenta, self.series(|x| x.mem.map(|m| f64::from(percent_of(m))))));
        }
        if let Some(swap) = s.swap {
            legend.push(Span::styled(format!("swap {:.0}% {} ", percent_of(swap), gb(swap)), Style::new().fg(theme.yellow)));
            series.push((theme.yellow, self.series(|x| x.swap.map(|m| f64::from(percent_of(m))))));
        }
        if let Some(vram) = s.gpu.as_ref().map(|g| g.vram).filter(|v| v.1 > 0) {
            legend.push(Span::styled(format!("VRAM {:.0}% {} ", percent_of(vram), gb(vram)), Style::new().fg(theme.green)));
            series.push((theme.green, self.series(|x| x.gpu.as_ref().map(|g| f64::from(percent_of(g.vram))))));
        }
        let inner = panel(buf, area, "memory", "", theme);
        if inner.height == 0 {
            return;
        }
        buf.set_line(inner.x, inner.y, &Line::from(legend), inner.width);
        chart(buf, Rect { y: inner.y + 1, height: inner.height - 1, ..inner }, &series, 100.0, ["0%".into(), "100%".into()], theme);
    }

    fn gpu(&self, buf: &mut Buffer, area: Rect, theme: &Theme) {
        let Some(g) = &self.current.gpu else {
            let inner = panel(buf, area, "GPU", "", theme);
            buf.set_stringn(inner.x, inner.y, "no amdgpu card", inner.width as usize, theme.dimmed());
            return;
        };
        let inner = panel(buf, area, "GPU", &format!("{:.0}% ", g.busy), theme);
        let bar_w = (inner.width as usize).saturating_sub(13);
        let rows: Vec<Line> = vec![
            Line::from([vec![Span::styled("usage  ", theme.dimmed())], meter_spans(g.busy, bar_w, heat(theme, g.busy), theme).to_vec(), vec![Span::styled(format!(" {:>3.0}%", g.busy), theme.text())]].concat()),
            Line::from(
                [vec![Span::styled("vram   ", theme.dimmed())], meter_spans(percent_of(g.vram), bar_w, theme.green, theme).to_vec(), vec![Span::styled(format!(" {:>3.0}%", percent_of(g.vram)), theme.text())]].concat(),
            ),
            Line::from(vec![Span::styled("       ", theme.dimmed()), Span::styled(format!("{} / {}", bytes(g.vram.0 as f64), bytes(g.vram.1 as f64)), theme.text())]),
            Line::from(vec![Span::styled("gtt    ", theme.dimmed()), Span::styled(format!("{} / {}", bytes(g.gtt.0 as f64), bytes(g.gtt.1 as f64)), theme.text())]),
            Line::from(vec![Span::styled("clock  ", theme.dimmed()), Span::styled(g.clock.map(|c| format!("{c} MHz")).unwrap_or_else(|| "–".into()), theme.text())]),
            Line::from(vec![Span::styled("power  ", theme.dimmed()), Span::styled(g.power.map(|p| format!("{p:.1} W")).unwrap_or_else(|| "–".into()), theme.text())]),
            Line::from(vec![
                Span::styled("temp   ", theme.dimmed()),
                Span::styled(g.temp.map(|t| format!("{t:.0}°C")).unwrap_or_else(|| "–".into()), Style::new().fg(heat(theme, g.temp.map_or(0.0, temp_heat)))),
            ]),
        ];
        for (i, line) in rows.iter().enumerate().take(inner.height as usize) {
            buf.set_line(inner.x, inner.y + i as u16, line, inner.width);
        }
    }

    fn temperatures(&self, buf: &mut Buffer, area: Rect, theme: &Theme) {
        let inner = panel(buf, area, "temperatures", "", theme);
        for (i, (name, celsius)) in self.sensors.iter().enumerate().take(inner.height as usize) {
            let value = format!("{celsius:>5.1}°C");
            let name_w = (inner.width as usize).saturating_sub(value.len() + 1);
            let line = Line::from(vec![Span::styled(format!("{:<name_w$} ", crate::widgets::kit::ui::ellipsize(name, name_w)), theme.text()), Span::styled(value, Style::new().fg(heat(theme, temp_heat(*celsius))))]);
            buf.set_line(inner.x, inner.y + i as u16, &line, inner.width);
        }
    }

    fn network(&self, buf: &mut Buffer, area: Rect, theme: &Theme) {
        let s = &self.current;
        let rx = self.series(|x| x.rx);
        let tx = self.series(|x| x.tx);
        let peak = rx.iter().chain(&tx).copied().fold(1024.0, f64::max) * 1.1;
        let detail = format!("↓ {}/s  ↑ {}/s ", bytes(s.rx.unwrap_or(0.0)), bytes(s.tx.unwrap_or(0.0)));
        let inner = panel(buf, area, "network", &detail, theme);
        chart(buf, inner, &[(theme.cyan, rx), (theme.magenta, tx)], peak, ["0".into(), format!("{}/s", bytes(peak))], theme);
    }

    fn disks(&self, buf: &mut Buffer, area: Rect, theme: &Theme) {
        let inner = panel(buf, area, "disks", "", theme);
        if inner.is_empty() {
            return;
        }
        buf.set_line(inner.x, inner.y, &Line::from(Span::styled(format!("{:<10}{:>9}{:>9}", "disk", "read/s", "write/s"), theme.dimmed())), inner.width);
        for (i, (name, read, write)) in self.disks.iter().enumerate().take(inner.height.saturating_sub(1) as usize) {
            let line = format!("{:<10}{:>9}{:>9}", crate::widgets::kit::ui::ellipsize(name, 9), bytes(*read), bytes(*write));
            buf.set_stringn(inner.x, inner.y + 1 + i as u16, line, inner.width as usize, theme.text());
        }
    }

    fn processes(&self, buf: &mut Buffer, area: Rect, theme: &Theme) {
        let inner = panel(buf, area, "processes", "by CPU ", theme);
        if inner.is_empty() {
            return;
        }
        let name_w = (inner.width as usize).saturating_sub(24);
        let header = format!("{:>7}  {:<name_w$}{:>7}{:>8}", "pid", "name", "cpu%", "mem");
        buf.set_stringn(inner.x, inner.y, header, inner.width as usize, Style::new().fg(theme.accent).add_modifier(Modifier::BOLD));
        for (i, p) in self.processes.iter().enumerate().take(inner.height.saturating_sub(1) as usize) {
            let line = Line::from(vec![
                Span::styled(format!("{:>7}  ", p.pid), theme.dimmed()),
                Span::styled(format!("{:<name_w$}", crate::widgets::kit::ui::ellipsize(&p.name, name_w)), theme.text()),
                Span::styled(format!("{:>6.1}%", p.cpu), Style::new().fg(heat(theme, p.cpu))),
                Span::styled(format!("{:>8}", bytes(p.rss as f64)), theme.text()),
            ]);
            buf.set_line(inner.x, inner.y + 1 + i as u16, &line, inner.width);
        }
    }

    fn spec(&self, ctx: &Ctx<Self>) -> PopupSpec {
        PopupSpec::new(format!("{} System", ctx.theme().icons().cpu), (self.params.width, self.params.height))
    }
}

/// `AMD Ryzen 5 8600G` from `/proc/cpuinfo`.
fn cpu_name() -> String {
    let model = read("/proc/cpuinfo").and_then(|c| c.lines().find(|l| l.starts_with("model name")).and_then(|l| l.split_once(':')).map(|(_, m)| m.trim().to_string())).unwrap_or_default();
    // drop the integrated graphics' name
    model.split(" w/ ").next().unwrap_or(&model).to_string()
}

impl RashellWidget for Sysmon {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        let params: Params = ctx.params().unwrap_or_default();
        // a tick a second: sampled at `interval` in the bar, every second
        // while the dashboard shows
        ctx.every(Duration::from_secs(1));
        let open = ctx.surfaces().any(|s| !s.is_bar());
        let mut sysmon = Sysmon {
            params,
            counters: Counters::default(),
            current: Sample::default(),
            history: VecDeque::new(),
            sensors: Vec::new(),
            disks: Vec::new(),
            processes: Vec::new(),
            ticks: 0,
            cpu_name: cpu_name(),
        };
        sysmon.tick(open);
        sysmon
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        match event {
            Event::Timer(_) => {
                self.ticks += 1;
                let open = ctx.surfaces().any(|s| !s.is_bar());
                if open || self.ticks.is_multiple_of(self.params.interval.max(1)) {
                    self.tick(open);
                    return Redraw::Yes;
                }
                Redraw::No
            }
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                Redraw::Yes
            }
            Event::Theme => Redraw::Yes,
            Event::Click { surface, .. } if ctx.surface(surface).is_some_and(SurfaceInfo::is_bar) => {
                ctx.toggle_popup(self.spec(ctx));
                Redraw::No
            }
            Event::Activate { .. } => {
                ctx.toggle_popup(self.spec(ctx));
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        if !surface.is_bar() {
            return surface.max;
        }
        let spans = self.bar_spans(ctx.theme());
        if crate::widgets::kit::ui::width(&spans) <= 1 {
            return (0, 0);
        }
        surface.extent(&spans)
    }

    fn render(&mut self, _ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        if surface.is_bar() {
            ui.segment(buf, 0, 0, &self.bar_spans(&theme), Some(0));
        } else {
            self.dashboard(buf, &theme);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::kit::testing::Harness;

    #[test]
    fn draws_at_any_size() {
        let mut h = Harness::<Sysmon>::new(r#"{"bar":["cpu","mem","gpu","temp","net","nope"]}"#);
        h.assert_any_size().assert_popup_any_size().assert_desktop_any_size();
        // with history, every panel filled
        for i in 0..3 {
            h.event(Event::Timer(crate::widgets::kit::TimerId(i)));
        }
        h.assert_any_size().assert_popup_any_size().assert_desktop_any_size();
    }

    #[test]
    fn the_icon_follows_the_load() {
        let theme = Theme::default();
        let mut sysmon = Sysmon {
            params: Params { bar: vec!["cpu".into()], ..Params::default() },
            counters: Counters::default(),
            current: Sample { cpu: Some(90.0), ..Sample::default() },
            history: VecDeque::new(),
            sensors: Vec::new(),
            disks: Vec::new(),
            processes: Vec::new(),
            ticks: 0,
            cpu_name: String::new(),
        };
        let spans = sysmon.bar_spans(&theme);
        assert_eq!(spans.len(), 3, "only the cpu: {spans:?}");
        assert_eq!((spans[1].style.fg, spans[2].style.fg), (Some(theme.red), Some(theme.red)));
        sysmon.current.cpu = Some(5.0);
        assert_eq!(sysmon.bar_spans(&theme)[1].style.fg, Some(theme.green));
    }

    #[test]
    fn parses_proc() {
        assert_eq!(cpu_times("cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1 2 3 4 0\nintr 5"), vec![(150, 1000), (6, 10)]);
        let meminfo = "MemTotal:       1000 kB\nMemFree: 10 kB\nMemAvailable:    250 kB\nSwapTotal: 400 kB\nSwapFree: 300 kB\n";
        assert_eq!(memory(meminfo), (Some((750 * 1024, 1000 * 1024)), Some((100 * 1024, 400 * 1024))));
        assert_eq!(memory("MemTotal: 10 kB\nMemAvailable: 5 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n").1, None);
        let dev = "Inter-|   Receive\n face |bytes\n    lo: 500 0 0 0 0 0 0 0 500 0\n  eth0: 1000 5 0 0 0 0 0 0 2000 3\n";
        assert_eq!(net_bytes(dev), Some((1000, 2000)));
        assert_eq!(bytes(1536.0), "1.5K");
        assert_eq!(bytes(12.0), "12B");
    }

    #[test]
    fn disks_are_whole_devices() {
        for name in ["nvme0n1", "sda", "vdb", "mmcblk0"] {
            assert!(whole_disk(name), "{name}");
        }
        for name in ["nvme0n1p2", "sda1", "loop0", "dm-0", "zram0", "mmcblk0p1"] {
            assert!(!whole_disk(name), "{name}");
        }
        let stats = " 259       0 nvme0n1 100 0 2000 0 50 0 4000 0 0 0 0\n 259       1 nvme0n1p1 1 0 20 0 1 0 40 0 0 0 0\n";
        assert_eq!(disk_sectors(stats), vec![("nvme0n1".to_string(), 2000, 4000)]);
    }

    #[test]
    fn sensors_get_short_names() {
        assert_eq!(chip_name("k10temp"), "cpu");
        assert_eq!(chip_name("amdgpu"), "gpu");
        assert_eq!(chip_name("r8169_0_700:00"), "eth");
        assert_eq!(chip_name("nvme"), "nvme");
        assert_eq!(meter(50.0, 4), ("━━".into(), "──".into()));
        assert_eq!(meter(150.0, 2), ("━━".into(), String::new()));
    }
}
