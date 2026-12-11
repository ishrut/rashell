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
          wallpaper.name = "nixos";
          bar.position = "bottom";
          widgets.apps.terminal = "foot";
        }
      '';
      description = ''
        System wide configuration, written to `/etc/xdg/rashell/config.toml`.
        A user's `~/.config/rashell/config.toml` takes precedence over it.
        See `config.example.toml` for the options.
      '';
    };

    systemd = {
      enable = lib.mkOption {
        type = lib.types.bool;
        default = false;
        description = ''
          Start rashell with a systemd user service, instead of
          `spawn-at-startup` in niri.
        '';
      };

      target = lib.mkOption {
        type = lib.types.str;
        default = "graphical-session.target";
        description = ''
          The systemd user target that starts and stops rashell.
          `niri-session` starts `graphical-session.target`.
        '';
      };
    };
  };

  config = lib.mkIf cfg.enable {
    environment.systemPackages = [ cfg.package ];

    environment.etc."xdg/rashell/config.toml" = lib.mkIf (cfg.settings != { }) {
      source = toml.generate "rashell-config.toml" cfg.settings;
    };

    systemd.user.services.rashell = lib.mkIf cfg.systemd.enable {
      description = "rashell, a terminal-themed shell for niri";
      documentation = [ "https://github.com/ishrut/rashell" ];
      partOf = [ cfg.systemd.target ];
      after = [ cfg.systemd.target ];
      wantedBy = [ cfg.systemd.target ];
      unitConfig.ConditionEnvironment = "WAYLAND_DISPLAY";
      serviceConfig = {
        ExecStart = lib.getExe cfg.package;
        ExecReload = "${lib.getExe cfg.package} msg reload";
        Restart = "on-failure";
        RestartSec = 1;
      };
    };
  };
}
