{
  config,
  lib,
  ...
}:
let
  cfg = config.services.modrinth-sync;
in
{
  options.services.modrinth-sync = {
    enable = lib.mkEnableOption "Modrinth folder sharing and offline Xaero waypoint synchronization";

    package = lib.mkOption {
      type = lib.types.package;
      description = "Package providing the modrinth-sync executable.";
    };

    interval = lib.mkOption {
      type = lib.types.str;
      default = "1min";
      description = "How often the user timer checks for new folders and waypoint changes.";
    };

    logLevel = lib.mkOption {
      type = lib.types.enum [
        "error"
        "warn"
        "info"
        "debug"
        "trace"
      ];
      default = "warn";
      description = "RUST_LOG level for the user service.";
    };

    sharedFolders.enable = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = "Create and update shared saves, schematics and screenshots symlinks. Disable when another tool such as nixrinth manages these directories. Existing links and data are left untouched when disabled; Xaero synchronization remains enabled.";
    };

    xaero = {
      waypoints.newestWins = lib.mkOption {
        type = lib.types.bool;
        default = false;
        description = "Resolve conflicting Xaero waypoint edits by keeping the newest waypoint file and warning.";
      };
      worldMap.newestWins = lib.mkOption {
        type = lib.types.bool;
        default = false;
        description = "Resolve conflicting Xaero world-map region files by keeping the newest file and warning.";
      };
    };
  };

  config = lib.mkIf cfg.enable {
    home.packages = [ cfg.package ];

    systemd.user.services.modrinth-sync = {
      Unit.Description = "Share Modrinth folders and synchronize Xaero waypoints";
      Service = {
        Type = "oneshot";
        Environment = [ "RUST_LOG=${cfg.logLevel}" ];
        ExecStart = lib.escapeShellArgs (
          [ (lib.getExe' cfg.package "modrinth-sync") ]
          ++ lib.optional (!cfg.sharedFolders.enable) "--no-shared-folders"
          ++ lib.optional cfg.xaero.waypoints.newestWins "--xaero-waypoints-newest-wins"
          ++ lib.optional cfg.xaero.worldMap.newestWins "--xaero-world-map-newest-wins"
        );
      };
      Install.WantedBy = [ "default.target" ];
    };

    systemd.user.timers.modrinth-sync = {
      Unit.Description = "Check Modrinth shared folders and Xaero waypoints";
      Timer = {
        OnStartupSec = cfg.interval;
        OnUnitActiveSec = cfg.interval;
        Unit = "modrinth-sync.service";
      };
      Install.WantedBy = [ "timers.target" ];
    };
  };
}
