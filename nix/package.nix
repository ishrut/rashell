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
, curl
}:

let
  # libraries loaded at runtime: wgpu opens vulkan and wayland itself
  runtimeLibs = [ wayland libxkbcommon vulkan-loader libglvnd ];
  # tools the services call (systemctl for power, curl for the weather).
  # They are appended to PATH, so the versions installed on the system are
  # preferred when present.
  runtimeTools = [ systemd curl ];
in
rustPlatform.buildRustPackage {
  pname = "rashell";
  version = (lib.importTOML ../Cargo.toml).package.version;
  # only what the build reads, so editing the README or the Nix modules
  # doesn't rebuild the package
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [ ../Cargo.toml ../Cargo.lock ../src ../config.example.toml ];
  };
  cargoLock.lockFile = ../Cargo.lock;

  # bindgenHook: the pipewire crate generates its bindings with clang
  nativeBuildInputs = [ pkg-config makeWrapper rustPlatform.bindgenHook ];
  buildInputs = runtimeLibs ++ [ pipewire ];

  # the scene tests rasterize with the system font, unavailable in the sandbox
  doCheck = false;

  postInstall = ''
    install -Dm644 config.example.toml $out/share/doc/rashell/config.example.toml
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
