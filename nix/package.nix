{ lib
, rustPlatform
, pkg-config
, makeWrapper
, wayland
, libxkbcommon
, vulkan-loader
, libglvnd
, pipewire
, systemd
}:

let
  # libraries loaded at runtime: wgpu opens vulkan and wayland itself
  runtimeLibs = [ wayland libxkbcommon vulkan-loader libglvnd ];
  # tools the services call. They are appended to PATH, so the versions
  # installed on the system are preferred when present.
  runtimeTools = [ systemd ];
in
rustPlatform.buildRustPackage {
  pname = "rashell";
  version = (lib.importTOML ../Cargo.toml).package.version;
  src = lib.cleanSource ../.;
  cargoLock.lockFile = ../Cargo.lock;

  # bindgenHook: the pipewire crate generates its bindings with clang
  nativeBuildInputs = [ pkg-config makeWrapper rustPlatform.bindgenHook ];
  buildInputs = runtimeLibs ++ [ pipewire ];

  # the scene tests rasterize with the system font, unavailable in the sandbox
  doCheck = false;

  postInstall = ''
    install -Dm644 config.example.toml $out/share/doc/rashell/config.example.toml
    # bundled widgets: prebuilt binaries, their scripts, and the SDK user widgets build against
    mkdir -p $out/libexec/rashell/widgets $out/share/rashell
    mv $out/bin/rashell-widget-* $out/libexec/rashell/widgets/
    cp -r widgets $out/share/rashell/widgets
    cp -r crates/rashell-widget $out/share/rashell/sdk
    wrapProgram $out/bin/rashell \
      --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath runtimeLibs} \
      --suffix PATH : ${lib.makeBinPath runtimeTools}
  '';

  passthru = { inherit runtimeLibs runtimeTools; };

  meta = {
    description = "A terminal-themed Wayland shell for niri";
    homepage = "https://github.com/ishrut/rashell";
    license = with lib.licenses; [ mit asl20 ];
    mainProgram = "rashell";
    platforms = lib.platforms.linux;
  };
}
