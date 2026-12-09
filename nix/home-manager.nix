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
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
      defaultText = lib.literalExpression "rashell.packages.\${system}.default";
      description = "The rashell package to use.";
    };

    settings = lib.mkOption {
      type = toml.type;
      default = { };
      example = lib.literalExpression ''
        {
          icons = "nerd";
          wallpaper.name = "nixos";
          theme.accent = "#fe8019";
          bar.right = [ "player" "network" "volume" "power" ];
        }
      '';
      description = ''
        Configuration written to `~/.config/rashell/config.toml`.
        See `config.example.toml` for the options.
      '';
    };

    wallpapers = lib.mkOption {
      type = lib.types.attrsOf lib.types.lines;
      default = { };
      example = { hello = "hello\nworld"; };
      description = ''
        Extra static ASCII art wallpapers, written to
        `~/.config/rashell/wallpapers/<name>.txt`.
      '';
    };

    systemd.enable = lib.mkOption {
      type = lib.types.bool;
      default = false;
      description = ''
        Start rashell with a systemd user service bound to
        `graphical-session.target`, instead of `spawn-at-startup` in niri.
      '';
    };
  };

  config = lib.mkIf cfg.enable {
    home.packages = [ cfg.package ];

    xdg.configFile = {
      "rashell/config.toml" = lib.mkIf (cfg.settings != { }) {
        source = toml.generate "rashell-config.toml" cfg.settings;
      };
    } // lib.mapAttrs' (name: text: lib.nameValuePair "rashell/wallpapers/${name}.txt" { inherit text; }) cfg.wallpapers;

    systemd.user.services.rashell = lib.mkIf cfg.systemd.enable {
      Unit = {
        Description = "rashell, a terminal-themed shell for niri";
        PartOf = [ "graphical-session.target" ];
        After = [ "graphical-session.target" ];
        ConditionEnvironment = "WAYLAND_DISPLAY";
      };
      Service = {
        ExecStart = lib.getExe cfg.package;
        ExecReload = "${lib.getExe cfg.package} msg reload";
        Restart = "on-failure";
        RestartSec = 1;
      };
      Install.WantedBy = [ "graphical-session.target" ];
    };
  };
}
