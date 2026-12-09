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
  };

  config = lib.mkIf cfg.enable {
    home.packages = [ cfg.package ];

    systemd.user.services.modrinth-sync = {
      Unit.Description = "Share Modrinth folders and synchronize Xaero waypoints";
      Service = {
        Type = "oneshot";
        Environment = [ "RUST_LOG=${cfg.logLevel}" ];
        ExecStart = lib.getExe' cfg.package "modrinth-sync";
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
