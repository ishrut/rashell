#!/usr/bin/env -S rashell widget run
//! System monitor: CPU, memory, temperature, GPU (amdgpu) and network
//! speed, read from `/proc` and `/sys`. In the bar a compact line, on the
//! desktop and in its popup (click it) graphs of the last minutes.
//!
//! ```rashell
//! name = "sysmon"
//! api = 1
//! surfaces = ["bar", "popup", "desktop"]
//! [params]
//! interval = 2                              # seconds between samples
//! bar = ["cpu", "mem", "temp"]              # also "gpu", "net"
//! ```

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use rashell_widget::prelude::*;
use rashell_widget::ratatui::widgets::{Sparkline, Widget};

/// Samples kept for the graphs.
const HISTORY: usize = 240;

#[derive(Deserialize)]
#[serde(default)]
struct Params {
    interval: u64,
    bar: Vec<String>,
}

impl Default for Params {
    fn default() -> Self {
        Self { interval: 2, bar: vec!["cpu".into(), "mem".into(), "temp".into()] }
    }
}

/// One reading of the system.
#[derive(Debug, Clone, Default, PartialEq)]
struct Sample {
    /// Percentages.
    cpu: Option<f32>,
    mem: Option<f32>,
    gpu: Option<f32>,
    /// Degrees Celsius.
    temp: Option<f32>,
    /// Bytes per second.
    rx: Option<f64>,
    tx: Option<f64>,
    /// Used and total memory in bytes.
    mem_bytes: Option<(u64, u64)>,
}

/// Counters to compute rates between samples.
#[derive(Default)]
struct Counters {
    cpu: Option<(u64, u64)>,
    net: Option<(u64, u64, Instant)>,
}

fn read(path: &str) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// `(busy, total)` jiffies of all CPUs.
fn cpu_times(stat: &str) -> Option<(u64, u64)> {
    let line = stat.lines().next()?.strip_prefix("cpu ")?;
    let fields: Vec<u64> = line.split_whitespace().filter_map(|f| f.parse().ok()).collect();
    let total: u64 = fields.iter().sum();
    // idle + iowait
    let idle = fields.get(3)? + fields.get(4).copied().unwrap_or(0);
    Some((total - idle, total))
}

/// `(used, total)` bytes of memory.
fn memory(meminfo: &str) -> Option<(u64, u64)> {
    let field = |name: &str| {
        meminfo.lines().find(|l| l.starts_with(name)).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<u64>().ok()).map(|kb| kb * 1024)
    };
    let total = field("MemTotal:")?;
    Some((total - field("MemAvailable:")?, total))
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

/// CPU temperature from the first known hwmon sensor.
fn temperature() -> Option<f32> {
    let entries = std::fs::read_dir("/sys/class/hwmon").ok()?;
    for entry in entries.flatten() {
        let dir = entry.path();
        let name = std::fs::read_to_string(dir.join("name")).unwrap_or_default();
        if ["k10temp", "coretemp", "zenpower", "cpu_thermal", "acpitz"].contains(&name.trim()) {
            let milli: f32 = std::fs::read_to_string(dir.join("temp1_input")).ok()?.trim().parse().ok()?;
            return Some(milli / 1000.0);
        }
    }
    None
}

/// Busy percentage of the first amdgpu card.
fn gpu() -> Option<f32> {
    for card in 0..4 {
        if let Some(busy) = read(&format!("/sys/class/drm/card{card}/device/gpu_busy_percent")) {
            return busy.trim().parse().ok();
        }
    }
    None
}

impl Counters {
    fn sample(&mut self) -> Sample {
        let mut sample = Sample::default();
        if let Some((busy, total)) = read("/proc/stat").as_deref().and_then(cpu_times) {
            if let Some((b0, t0)) = self.cpu
                && total > t0
            {
                sample.cpu = Some((busy - b0) as f32 * 100.0 / (total - t0) as f32);
            }
            self.cpu = Some((busy, total));
        }
        if let Some((used, total)) = read("/proc/meminfo").as_deref().and_then(memory) {
            sample.mem = Some(used as f32 * 100.0 / total.max(1) as f32);
            sample.mem_bytes = Some((used, total));
        }
        if let Some((rx, tx)) = read("/proc/net/dev").as_deref().and_then(net_bytes) {
            let now = Instant::now();
            if let Some((rx0, tx0, then)) = self.net {
                let secs = now.duration_since(then).as_secs_f64().max(0.001);
                sample.rx = Some(rx.saturating_sub(rx0) as f64 / secs);
                sample.tx = Some(tx.saturating_sub(tx0) as f64 / secs);
            }
            self.net = Some((rx, tx, now));
        }
        sample.temp = temperature();
        sample.gpu = gpu();
        sample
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

struct Sysmon {
    params: Params,
    counters: Counters,
    current: Sample,
    history: VecDeque<Sample>,
}

impl Sysmon {
    fn tick(&mut self) {
        self.current = self.counters.sample();
        if self.history.len() >= HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(self.current.clone());
    }

    fn bar_spans(&self, theme: &Theme) -> Vec<Span<'static>> {
        let s = &self.current;
        let mut spans = vec![Span::raw(" ")];
        for item in &self.params.bar {
            let (label, value, color) = match item.as_str() {
                "cpu" => ("cpu", s.cpu.map(|v| format!("{v:.0}%")), heat(theme, s.cpu.unwrap_or(0.0))),
                "mem" => ("mem", s.mem.map(|v| format!("{v:.0}%")), heat(theme, s.mem.unwrap_or(0.0))),
                "gpu" => ("gpu", s.gpu.map(|v| format!("{v:.0}%")), heat(theme, s.gpu.unwrap_or(0.0))),
                "temp" => ("", s.temp.map(|v| format!("{v:.0}°")), heat(theme, s.temp.map_or(0.0, |t| (t - 30.0) * 1.6))),
                "net" => ("", s.rx.zip(s.tx).map(|(r, t)| format!("↓{} ↑{}", bytes(r), bytes(t))), theme.cyan),
                _ => continue,
            };
            let Some(value) = value else { continue };
            if !label.is_empty() {
                spans.push(Span::styled(format!("{label} "), theme.dimmed()));
            }
            spans.push(Span::styled(format!("{value} "), Style::new().fg(color)));
        }
        spans
    }

    /// The graphs, for the desktop and the popup.
    fn graphs(&self, buf: &mut Buffer, theme: &Theme) {
        let area = buf.area;
        let s = &self.current;
        let series = |f: fn(&Sample) -> Option<f32>| -> Option<Vec<u64>> {
            f(s)?;
            Some(self.history.iter().map(|x| f(x).unwrap_or(0.0).round() as u64).collect())
        };
        let net = |f: fn(&Sample) -> Option<f64>| -> Option<Vec<u64>> {
            f(s)?;
            Some(self.history.iter().map(|x| f(x).unwrap_or(0.0) as u64).collect())
        };
        let rows: Vec<Row> = vec![
            (format!("cpu {:>4}", s.cpu.map(|v| format!("{v:.0}%")).unwrap_or_default()), series(|x| x.cpu), heat(theme, s.cpu.unwrap_or(0.0)), Some(100)),
            (
                format!("mem {:>4}", s.mem.map(|v| format!("{v:.0}%")).unwrap_or_default()),
                series(|x| x.mem),
                heat(theme, s.mem.unwrap_or(0.0)),
                Some(100),
            ),
            (format!("gpu {:>4}", s.gpu.map(|v| format!("{v:.0}%")).unwrap_or_default()), series(|x| x.gpu), heat(theme, s.gpu.unwrap_or(0.0)), Some(100)),
            (format!("tmp {:>4}", s.temp.map(|v| format!("{v:.0}°")).unwrap_or_default()), series(|x| x.temp), heat(theme, s.temp.map_or(0.0, |t| (t - 30.0) * 1.6)), Some(100)),
            (format!("↓ {:>6}", s.rx.map(bytes).unwrap_or_default()), net(|x| x.rx), theme.cyan, None),
            (format!("↑ {:>6}", s.tx.map(bytes).unwrap_or_default()), net(|x| x.tx), theme.magenta, None),
        ];
        let rows: Vec<_> = rows.into_iter().filter(|r| r.1.is_some()).collect();
        if rows.is_empty() || area.height == 0 {
            return;
        }
        let label_w = 9.min(area.width);
        let row_h = (area.height / rows.len() as u16).max(1);
        for (i, (label, data, color, max)) in rows.into_iter().enumerate() {
            let y = i as u16 * row_h;
            if y >= area.height {
                break;
            }
            buf.set_stringn(0, y, &label, label_w as usize, Style::new().fg(color));
            let graph = Rect::new(label_w, y, area.width.saturating_sub(label_w), row_h.min(area.height - y));
            if graph.is_empty() {
                continue;
            }
            let data = data.unwrap_or_default();
            // the newest samples, as many as fit
            let shown: Vec<u64> = data.iter().skip(data.len().saturating_sub(graph.width as usize)).copied().collect();
            let mut spark = Sparkline::default().data(&shown).style(Style::new().fg(color));
            if let Some(max) = max {
                spark = spark.max(max);
            }
            spark.render(graph, buf);
        }
    }
}

/// A graph: label, samples (`None` when the system has no such value),
/// color and maximum (`None` scales to the data).
type Row = (String, Option<Vec<u64>>, Color, Option<u64>);

/// Green, yellow or red for a percentage.
fn heat(theme: &Theme, percent: f32) -> Color {
    match percent {
        p if p >= 85.0 => theme.red,
        p if p >= 60.0 => theme.yellow,
        _ => theme.green,
    }
}

impl RashellWidget for Sysmon {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        let params: Params = ctx.params().unwrap_or_default();
        ctx.every(Duration::from_secs(params.interval.max(1)));
        let mut sysmon = Sysmon { params, counters: Counters::default(), current: Sample::default(), history: VecDeque::new() };
        sysmon.tick();
        sysmon
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        match event {
            Event::Timer(_) => {
                self.tick();
                Redraw::Yes
            }
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                Redraw::Yes
            }
            Event::Theme => Redraw::Yes,
            Event::Click { surface, .. } if ctx.surface(surface).is_some_and(SurfaceInfo::is_bar) => {
                ctx.toggle_popup(PopupSpec::new("system", (60, 14)));
                Redraw::No
            }
            Event::Activate { .. } => {
                ctx.toggle_popup(PopupSpec::new("system", (60, 14)));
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
        if rashell_widget::ui::width(&spans) <= 1 {
            return (0, 0);
        }
        surface.extent(&spans)
    }

    fn render(&mut self, _ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        if surface.is_bar() {
            ui.segment(buf, 0, 0, &self.bar_spans(&theme), Some(0));
        } else {
            self.graphs(buf, &theme);
        }
    }
}

fn main() {
    rashell_widget::run::<Sysmon>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rashell_widget::testing::Harness;

    #[test]
    fn draws_at_any_size() {
        let mut h = Harness::<Sysmon>::new(r#"{"bar":["cpu","mem","gpu","temp","net","nope"]}"#);
        h.assert_any_size().assert_popup_any_size().assert_desktop_any_size();
        h.event(Event::Timer(rashell_widget::TimerId(1)));
        h.assert_any_size().assert_desktop_any_size();
    }

    #[test]
    fn parses_proc() {
        assert_eq!(cpu_times("cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1 2 3"), Some((150, 1000)));
        assert_eq!(memory("MemTotal:       1000 kB\nMemFree: 10 kB\nMemAvailable:    250 kB\n"), Some((750 * 1024, 1000 * 1024)));
        let dev = "Inter-|   Receive\n face |bytes\n    lo: 500 0 0 0 0 0 0 0 500 0\n  eth0: 1000 5 0 0 0 0 0 0 2000 3\n";
        assert_eq!(net_bytes(dev), Some((1000, 2000)));
        assert_eq!(bytes(1536.0), "1.5K");
        assert_eq!(bytes(12.0), "12B");
    }
}
