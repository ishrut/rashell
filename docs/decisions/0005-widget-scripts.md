# 0005: Widgets are Rust scripts running in their own processes

- Status: superseded by 0006
- Date: 2026-12-09

## Context

Every bar module and popup is hardcoded (`Module` in `src/bar.rs`, the
`Content` impls in `src/popup/`), so users can't add widgets. TODO §16 left
the plugin runtime open: WASM, Lua, or a separate process. We want widgets to
be written in Rust, as single-file scripts in the style of rust-script.

## Decision

- Each widget is a `.rs` file with an embedded ```` ```cargo ```` manifest and
  a ```` ```rashell ```` metadata block. rashell generates a cargo project from
  it in `~/.cache/rashell/widgets/`, builds it with a shared target dir, and
  caches the binary by content hash. rust-script itself is not a dependency.
- Each widget runs **in its own process**, supervised by the daemon. It speaks
  a versioned postcard protocol over a socketpair on fd 3: state topics,
  actions, input, and cell diffs of the surfaces it draws.
- Widgets implement the `RashellWidget` trait from the `rashell-widget` SDK
  crate. The name sets it apart from ratatui's `Widget`.
- **The built-in modules become bundled scripts** using the same API. They are
  prebuilt with the shell through `crates/rashell-bundled`.
- User widgets live in `$XDG_CONFIG_HOME/rashell/widgets/<name>.rs` and
  override a bundled widget of the same name.
- Surfaces: bar slots, popups, desktop widgets and launcher providers.

Details: `docs/design/widgets.md`.

## Alternatives considered

- **In-process dylibs.** These would be the fastest. But Rust has no stable
  ABI, so a widget would need the exact rustc and SDK build of the shell. A
  panic or segfault in a user widget would take the shell down, and unloading
  a library is unsafe.
- **WASM (wasmtime).** It is sandboxed and works with any language, but it is
  a heavy dependency, needs ABI design work, and authors would have to build
  for a WASM target.
- **Lua or Rhai.** These are easy to embed, but they aren't Rust, they are
  slower for per-cell drawing, and Lua needs a C dependency.
- **Keeping the built-ins in-process behind the same trait.** This would
  start faster and need no build step for them. We chose a single code path
  instead, with prebuilt binaries, so the built-ins prove the API.

## Consequences

- A crashing user widget only blanks its own slot.
- Writing a user widget needs `cargo` at runtime. `rashell doctor` checks for
  it, and the bundled widgets are prebuilt so they don't need it.
- About a dozen small processes replace the in-process modules. This costs a
  few MB each, and serializing small cell diffs adds sub-millisecond latency.
- Images in widgets need a shared-memory path (memfd), which comes later.
- Widgets run as the user without a sandbox. Process isolation protects
  against crashes, not malicious code. Permissions stay in TODO §16.
- The services keep their current shape. A publisher turns
  `services::Status` into API topics, and it can move to `bus::Watch` later
  without changing the API.
