{
  description = "rashell: a terminal-themed Wayland shell for niri, built with raclettui";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    utils.url = "github:numtide/flake-utils";
  };

  outputs = { self, nixpkgs, utils }:
    utils.lib.eachSystem [ "x86_64-linux" "aarch64-linux" ] (system:
      let
        pkgs = import nixpkgs { inherit system; };
        rashell = pkgs.callPackage ./nix/package.nix { };
      in
      {
        packages.default = rashell;
        packages.rashell = rashell;

        apps.default = utils.lib.mkApp { drv = rashell; };

        checks.package = rashell;

        devShells.default = pkgs.mkShell {
          inputsFrom = [ rashell ];
          packages = with pkgs; [
            cargo
            rustc
            rustfmt
            clippy
            rust-analyzer
          ] ++ rashell.runtimeTools;

          LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath rashell.runtimeLibs;
          RUST_SRC_PATH = pkgs.rustPlatform.rustLibSrc;
        };
      }
    ) // {
      overlays.default = final: prev: {
        rashell = final.callPackage ./nix/package.nix { };
      };

      nixosModules.default = import ./nix/nixos.nix self;
      nixosModules.rashell = self.nixosModules.default;

      homeModules.default = import ./nix/home-manager.nix self;
      homeModules.rashell = self.homeModules.default;
      # the older name, kept for configurations that use it
      homeManagerModules = self.homeModules;
    };
}
