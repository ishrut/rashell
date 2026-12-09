//! Widget scripts, compiled the way rust-script compiles scripts.
//!
//! A script is one `.rs` file. Its leading `//!` doc comment may hold two
//! fenced blocks: ```` ```cargo ```` with `[dependencies]` (like rust-script)
//! and ```` ```rashell ```` with the widget's metadata and param defaults.
//!
//! [`build`] turns it into a cargo project in
//! `~/.cache/rashell/widgets/<name>-<hash>/` with `rashell-widget` and
//! `serde` added, builds it with a target directory shared by every widget
//! (so dependencies compile once), and keeps the binary in
//! `~/.cache/rashell/bin/<name>-<hash>`. The hash covers the script and the
//! SDK, so an unchanged script starts without running cargo.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// What a script declares.
#[derive(Debug, Clone, PartialEq)]
pub struct Script {
    pub path: PathBuf,
    pub source: String,
    /// `[dependencies]` of the cargo block.
    pub dependencies: toml::Table,
    pub meta: Meta,
}

/// The `rashell` block.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Meta {
    /// The widget's name, the file name when unset.
    pub name: Option<String>,
    /// Widget API version, see `rashell_widget::api::API_VERSION`.
    pub api: Option<u32>,
    /// Surfaces the widget can draw (`"bar"`).
    pub surfaces: Vec<String>,
    /// Launcher providers etc., for later surfaces.
    pub provides: Vec<String>,
    /// Default params.
    pub params: toml::Table,
    /// Present on launcher providers.
    pub launcher: Option<LauncherMeta>,
}

/// The `[launcher]` table of a provider.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LauncherMeta {
    /// Queries starting with it go to this provider only, without it.
    pub prefix: Option<String>,
    /// Asked for queries without a prefix too. Defaults to `true` without
    /// a prefix and `false` with one.
    pub global: Option<bool>,
}

impl Script {
    pub fn load(path: &Path) -> Result<Self, String> {
        let source = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::parse(path, source).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn parse(path: &Path, source: String) -> Result<Self, String> {
        let doc = doc_comment(&source);
        let dependencies = match fence(&doc, "cargo") {
            Some(text) => {
                let mut table: toml::Table = toml::from_str(&text).map_err(|e| format!("cargo block: {e}"))?;
                let dependencies = match table.remove("dependencies") {
                    Some(toml::Value::Table(deps)) => deps,
                    Some(_) => return Err("cargo block: [dependencies] must be a table".into()),
                    None => toml::Table::new(),
                };
                if let Some(key) = table.keys().next() {
                    return Err(format!("cargo block: only [dependencies] is supported, not `{key}`"));
                }
                if dependencies.contains_key("rashell-widget") {
                    return Err("cargo block: rashell-widget is added by rashell, remove it".into());
                }
                dependencies
            }
            None => toml::Table::new(),
        };
        let meta = match fence(&doc, "rashell") {
            Some(text) => toml::from_str(&text).map_err(|e| format!("rashell block: {e}"))?,
            None => Meta::default(),
        };
        Ok(Self { path: path.to_path_buf(), source, dependencies, meta })
    }

    /// The widget's name: from its `rashell` block, or the file name.
    pub fn name(&self) -> String {
        self.meta.name.clone().unwrap_or_else(|| self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "widget".into()))
    }

    /// Identifies this script built against `sdk`.
    pub fn hash(&self, sdk: &Path) -> String {
        let mut hash = Fnv::new();
        hash.write(self.source.as_bytes());
        hash.write(b"\0");
        hash.write(env!("CARGO_PKG_VERSION").as_bytes());
        hash.write(b"\0");
        hash.write(sdk.to_string_lossy().as_bytes());
        // the SDK's sources, so a changed SDK rebuilds the widgets (dev builds)
        for file in sdk_files(sdk) {
            hash.write(file.to_string_lossy().as_bytes());
            if let Ok(bytes) = std::fs::read(&file) {
                hash.write(&bytes);
            }
        }
        format!("{:016x}", hash.0)
    }

    /// The generated `Cargo.toml`.
    pub fn manifest(&self, sdk: &Path) -> String {
        let mut deps = toml::Table::new();
        let mut sdk_dep = toml::Table::new();
        sdk_dep.insert("path".into(), sdk.to_string_lossy().into_owned().into());
        deps.insert("rashell-widget".into(), sdk_dep.into());
        let mut serde = toml::Table::new();
        serde.insert("version".into(), "1".into());
        serde.insert("features".into(), toml::Value::Array(vec!["derive".into()]));
        deps.insert("serde".into(), serde.into());
        // the script's own (its serde wins)
        deps.extend(self.dependencies.clone());

        let bin = binary_name(&self.name());
        let mut doc = toml::Table::new();
        let mut package = toml::Table::new();
        package.insert("name".into(), bin.clone().into());
        package.insert("version".into(), "0.0.0".into());
        package.insert("edition".into(), "2024".into());
        package.insert("publish".into(), false.into());
        doc.insert("package".into(), package.into());
        let mut target = toml::Table::new();
        target.insert("name".into(), bin.into());
        target.insert("path".into(), "main.rs".into());
        doc.insert("bin".into(), toml::Value::Array(vec![target.into()]));
        doc.insert("dependencies".into(), deps.into());
        let mut release = toml::Table::new();
        release.insert("strip".into(), true.into());
        let mut profile = toml::Table::new();
        profile.insert("release".into(), release.into());
        doc.insert("profile".into(), profile.into());
        // never part of a workspace found above the cache
        doc.insert("workspace".into(), toml::Table::new().into());
        toml::to_string(&doc).unwrap_or_default()
    }

    /// The source to compile: the shebang line blanked, so line numbers in
    /// compiler errors match the script.
    pub fn main_rs(&self) -> String {
        match self.source.strip_prefix("#!") {
            Some(rest) if !rest.starts_with('[') => {
                let end = rest.find('\n').unwrap_or(rest.len());
                rest[end..].to_string()
            }
            _ => self.source.clone(),
        }
    }
}

/// Lines of the script's leading `//!` comment, without the `//!`.
fn doc_comment(source: &str) -> Vec<String> {
    let mut lines = source.lines().peekable();
    if lines.peek().is_some_and(|l| l.starts_with("#!") && !l.starts_with("#![")) {
        lines.next();
    }
    lines
        .skip_while(|l| l.trim().is_empty())
        .take_while(|l| l.trim_start().starts_with("//!"))
        .map(|l| {
            let text = l.trim_start().trim_start_matches("//!");
            text.strip_prefix(' ').unwrap_or(text).to_string()
        })
        .collect()
}

/// The contents of the ```` ```lang ```` block of `doc`.
fn fence(doc: &[String], lang: &str) -> Option<String> {
    let start = doc.iter().position(|l| l.trim() == format!("```{lang}"))?;
    let body: Vec<&str> = doc[start + 1..].iter().take_while(|l| l.trim() != "```").map(String::as_str).collect();
    Some(body.join("\n"))
}

/// Cargo package and binary name for a widget.
pub fn binary_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    format!("rashell-widget-{}", clean.trim_matches('-'))
}

/// The SDK's source files, sorted.
fn sdk_files(sdk: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs" || e == "toml") {
                out.push(path);
            }
        }
    }
    let mut files = vec![sdk.join("Cargo.toml")];
    walk(&sdk.join("src"), &mut files);
    files.sort();
    files
}

/// 64 bit FNV-1a, a stable hash for cache keys.
struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// `~/.cache/rashell`, or under `$XDG_CACHE_HOME`.
pub fn cache_dir() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| crate::config::home().join(".cache"))
        .join("rashell")
}

/// Where cargo output goes while building.
pub enum Output<'a> {
    /// Shown as it happens (`rashell widget build`).
    Inherit,
    /// Each line to a callback.
    Lines(&'a mut dyn FnMut(&str)),
}

/// Builds `script` against `sdk` into `cache`, unless a binary for this
/// exact script is there already. Returns the binary.
pub fn build(script: &Script, sdk: &Path, cache: &Path, output: Output) -> Result<PathBuf, String> {
    let name = script.name();
    let hash = script.hash(sdk);
    let bin_dir = cache.join("bin");
    let binary = bin_dir.join(format!("{}-{hash}", binary_name(&name)));
    if binary.is_file() {
        return Ok(binary);
    }
    let project = cache.join("widgets").join(format!("{}-{hash}", binary_name(&name)));
    let target = cache.join("target");
    std::fs::create_dir_all(&project).map_err(|e| format!("{}: {e}", project.display()))?;
    std::fs::create_dir_all(&bin_dir).map_err(|e| format!("{}: {e}", bin_dir.display()))?;
    std::fs::write(project.join("Cargo.toml"), script.manifest(sdk)).map_err(|e| e.to_string())?;
    std::fs::write(project.join("main.rs"), script.main_rs()).map_err(|e| e.to_string())?;

    let mut cargo = Command::new(std::env::var_os("RASHELL_CARGO").unwrap_or_else(|| "cargo".into()));
    cargo
        .args(["build", "--release", "--color", "never", "--manifest-path"])
        .arg(project.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", &target)
        .stdin(Stdio::null());
    let status = match output {
        Output::Inherit => cargo.status().map_err(|e| format!("cannot run cargo: {e}"))?,
        Output::Lines(_) => {
            // cargo writes its progress and errors to stderr
            let mut child = cargo.stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| format!("cannot run cargo: {e}"))?;
            let mut log = String::new();
            if let Some(mut stderr) = child.stderr.take() {
                let mut text = String::new();
                let _ = stderr.read_to_string(&mut text);
                if let Output::Lines(callback) = output {
                    text.lines().for_each(&mut *callback);
                }
                log = text;
            }
            let _ = std::fs::write(project.join("build.log"), &log);
            let status = child.wait().map_err(|e| e.to_string())?;
            if !status.success() {
                return Err(format!("building {name} failed:\n{}", errors(&log)));
            }
            status
        }
    };
    if !status.success() {
        return Err(format!("building {name} failed"));
    }

    let built = target.join("release").join(binary_name(&name));
    let partial = bin_dir.join(format!(".{}-{hash}.partial", binary_name(&name)));
    std::fs::copy(&built, &partial).map_err(|e| format!("{}: {e}", built.display()))?;
    std::fs::rename(&partial, &binary).map_err(|e| e.to_string())?;
    // older builds of the same widget
    if let Ok(entries) = std::fs::read_dir(&bin_dir) {
        let prefix = format!("{}-", binary_name(&name));
        for entry in entries.flatten() {
            let file = entry.file_name().to_string_lossy().into_owned();
            if file.starts_with(&prefix) && entry.path() != binary && file[prefix.len()..].len() == 16 {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    Ok(binary)
}

/// The error messages of a cargo log, without the progress lines.
fn errors(log: &str) -> String {
    let lines: Vec<&str> = log
        .lines()
        .filter(|l| {
            let t = l.trim_start();
            !(t.starts_with("Compiling") || t.starts_with("Updating") || t.starts_with("Locking") || t.starts_with("Downloaded") || t.starts_with("Downloading") || t.starts_with("Adding"))
        })
        .collect();
    let tail = lines.len().saturating_sub(40);
    lines[tail..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPT: &str = r#"#!/usr/bin/env -S rashell widget run
//! A widget.
//!
//! ```cargo
//! [dependencies]
//! chrono = "0.4"
//! ```
//!
//! ```rashell
//! name = "my widget"
//! api = 1
//! surfaces = ["bar"]
//! [params]
//! format = "%H"
//! ```
fn main() {}
"#;

    fn parse(source: &str) -> Result<Script, String> {
        Script::parse(Path::new("/w/thing.rs"), source.to_string())
    }

    #[test]
    fn parses_both_blocks() {
        let script = parse(SCRIPT).unwrap();
        assert_eq!(script.name(), "my widget");
        assert_eq!(script.meta.api, Some(1));
        assert_eq!(script.meta.surfaces, ["bar"]);
        assert_eq!(script.meta.params["format"].as_str(), Some("%H"));
        assert_eq!(script.dependencies["chrono"].as_str(), Some("0.4"));
        // the shebang is blanked, lines stay where they were
        assert!(script.main_rs().starts_with("\n//! A widget."));
        assert_eq!(script.main_rs().lines().count(), SCRIPT.lines().count());
    }

    #[test]
    fn blocks_are_optional() {
        let script = parse("fn main() {}\n").unwrap();
        assert_eq!(script.name(), "thing");
        assert!(script.dependencies.is_empty());
        assert_eq!(script.meta, Meta::default());
        // `#![...]` is an attribute, not a shebang
        assert_eq!(parse("#![allow(unused)]\nfn main() {}").unwrap().main_rs(), "#![allow(unused)]\nfn main() {}");
    }

    #[test]
    fn bad_blocks_are_reported() {
        let block = |lang: &str, body: &str| format!("//! ```{lang}\n//! {body}\n//! ```\nfn main() {{}}\n");
        assert!(parse(&block("cargo", "[dependencies]\n//! rashell-widget = \"1\"")).unwrap_err().contains("added by rashell"));
        assert!(parse(&block("cargo", "[package]\n//! name = \"x\"")).unwrap_err().contains("only [dependencies]"));
        assert!(parse(&block("cargo", "[dependencies")).is_err());
        assert!(parse(&block("rashell", "nmae = \"typo\"")).is_err());
    }

    #[test]
    fn manifest_adds_the_sdk_and_serde() {
        let script = parse(SCRIPT).unwrap();
        let manifest: toml::Table = toml::from_str(&script.manifest(Path::new("/sdk"))).unwrap();
        let deps = manifest["dependencies"].as_table().unwrap();
        assert_eq!(deps["rashell-widget"]["path"].as_str(), Some("/sdk"));
        assert!(deps.contains_key("serde") && deps.contains_key("chrono"));
        assert_eq!(manifest["package"]["name"].as_str(), Some("rashell-widget-my-widget"));
        assert!(manifest.contains_key("workspace"));
    }

    #[test]
    fn hash_follows_the_source() {
        let sdk = Path::new("/nonexistent");
        let a = parse(SCRIPT).unwrap();
        let b = parse(&SCRIPT.replace("%H", "%M")).unwrap();
        assert_eq!(a.hash(sdk), parse(SCRIPT).unwrap().hash(sdk));
        assert_ne!(a.hash(sdk), b.hash(sdk));
        assert_eq!(a.hash(sdk).len(), 16);
    }

    #[test]
    fn binary_names_are_clean() {
        assert_eq!(binary_name("My Widget!"), "rashell-widget-my-widget");
        assert_eq!(binary_name("cpu.graph"), "rashell-widget-cpu-graph");
    }
}

/// Builds the bundled template through the whole pipeline with cargo, into
/// a scratch cache. Slow and needs the crates (network or a filled
/// registry): `cargo test -- --ignored builds_the_template`.
#[cfg(test)]
#[test]
#[ignore = "runs cargo, see the comment"]
fn builds_the_template() {
    let cache = tempfile::tempdir().unwrap();
    let path = super::bundled_dir().unwrap().join("template.rs");
    let script = Script::load(&path).unwrap();
    let sdk = super::sdk_dir().unwrap();
    let mut lines = Vec::new();
    let mut log = |line: &str| lines.push(line.to_string());
    let binary = build(&script, &sdk, cache.path(), Output::Lines(&mut log)).unwrap();
    assert!(binary.is_file() && binary.starts_with(cache.path().join("bin")));
    // the second time it is cached
    let started = std::time::Instant::now();
    assert_eq!(build(&script, &sdk, cache.path(), Output::Lines(&mut |_| {})).unwrap(), binary);
    assert!(started.elapsed() < std::time::Duration::from_secs(2));

    // a broken script reports the compiler's error
    let broken = Script::parse(&cache.path().join("broken.rs"), "fn main() { let x: u8 = \"no\"; }\n".into()).unwrap();
    let error = build(&broken, &sdk, cache.path(), Output::Lines(&mut |_| {})).unwrap_err();
    assert!(error.contains("mismatched types"), "{error}");
}
