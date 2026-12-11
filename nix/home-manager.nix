self:
{ config, lib, pkgs, ... }:

let
  cfg = config.programs.rashell;
  toml = pkgs.formats.toml { };
in
{
  options.programs.rashell = {
    enable = lib.mkEnableOption "rashell, a terminal-themed shell for niri";

    package = lib.mkOption {
      type = lib.types.package;
      # built with your nixpkgs, so its Vulkan loader and glibc match the
      # GPU drivers of your system
      default = pkgs.callPackage ./package.nix { };
      defaultText = lib.literalExpression "pkgs.callPackage \"\${rashell}/nix/package.nix\" { }";
      example = lib.literalExpression "inputs.rashell.packages.\${pkgs.stdenv.hostPlatform.system}.default";
      description = ''
        The rashell package to use. The default builds it with your nixpkgs
        (it needs Rust 1.92 or newer); `rashell.packages.''${system}.default`
        is the one built with rashell's own pinned nixpkgs.
      '';
    };

    settings = lib.mkOption {
      type = toml.type;
      default = { };
      example = lib.literalExpression ''
        {
          icons = "nerd";
          font = "''${pkgs.nerd-fonts.jetbrains-mono}/share/fonts/truetype/NerdFonts/JetBrainsMono/JetBrainsMonoNerdFontMono-Regular.ttf";
          wallpaper.name = "nixos";
          theme.accent = "#fe8019";
          bar.right = [ "player" "network" "volume" "power" ];
        }
      '';
      description = ''
        Configuration written to `~/.config/rashell/config.toml`. A running
        rashell picks up the new file after `home-manager switch`. See
        `config.example.toml` for the options.
      '';
    };

    wallpapers = lib.mkOption {
      type = lib.types.attrsOf (lib.types.either lib.types.path lib.types.lines);
      default = { };
      example = lib.literalExpression ''
        {
          hello = "hello\nworld";
          beach = ./beach.jpg;
        }
      '';
      description = ''
        Extra wallpapers in `~/.config/rashell/wallpapers/`: text is ASCII
        art (`<name>.txt`), a path is a picture (PNG, JPEG, SVG), linked
        with its own extension (`<name>.jpg`).
      '';
    };

    systemd = {
      enable = lib.mkOption {
        type = lib.types.bool;
        default = false;
        description = ''
          Start rashell with a systemd user service, instead of
          `spawn-at-startup` in niri. Upgrading the package restarts it.
        '';
      };

      target = lib.mkOption {
        type = lib.types.str;
        default = config.wayland.systemd.target;
        defaultText = lib.literalExpression "config.wayland.systemd.target";
        example = "niri.service";
        description = ''
          The systemd user target that starts and stops rashell, by default
          `graphical-session.target`, which `niri-session` starts.
        '';
      };
    };
  };

  config = lib.mkIf cfg.enable {
    home.packages = [ cfg.package ];

    xdg.configFile = {
      "rashell/config.toml" = lib.mkIf (cfg.settings != { }) {
        source = toml.generate "rashell-config.toml" cfg.settings;
      };
    } // lib.mapAttrs' (name: wallpaper:
      # a path, or a string holding one ("''${pkgs.foo}/bar.jpg"), rather than art
      if lib.isPath wallpaper || (lib.hasPrefix "/" wallpaper && !lib.hasInfix "\n" wallpaper) then
        # the name can't carry the store path's context
        let extension = lib.last (lib.splitString "." (builtins.unsafeDiscardStringContext (baseNameOf (toString wallpaper))));
        in lib.nameValuePair "rashell/wallpapers/${name}.${extension}" { source = wallpaper; }
      else
        lib.nameValuePair "rashell/wallpapers/${name}.txt" { text = wallpaper; }
    ) cfg.wallpapers;

    systemd.user.services.rashell = lib.mkIf cfg.systemd.enable {
      Unit = {
        Description = "rashell, a terminal-themed shell for niri";
        Documentation = "https://github.com/ishrut/rashell";
        PartOf = [ cfg.systemd.target ];
        After = [ cfg.systemd.target ];
        ConditionEnvironment = "WAYLAND_DISPLAY";
      };
      Service = {
        ExecStart = lib.getExe cfg.package;
        ExecReload = "${lib.getExe cfg.package} msg reload";
        Restart = "on-failure";
        RestartSec = 1;
      };
      Install.WantedBy = [ cfg.systemd.target ];
    };
  };
}
