# Run with: nix eval --offline --impure --json --file nix/tests.nix
let
  flake = builtins.getFlake "git+file://${toString ../.}";
  pkgs = import flake.inputs.nixpkgs { system = builtins.currentSystem; };
  inherit (pkgs) lib;
  evaluate =
    settings:
    (lib.evalModules {
      specialArgs.pkgs = pkgs // {
        writeText =
          _: text:
          let
            manifest = builtins.fromJSON text;
          in
          assert manifest.state_directory == "/home/test/.local/state/xaero-sync";
          assert
            manifest.groups.main.instances == [
              "a"
              "b"
            ];
          assert
            manifest.groups.main.waypoints == {
              enable = true;
              conflict_policy = "preserve";
            };
          assert
            manifest.groups.main.world_map == {
              enable = true;
              conflict_policy = "newest_wins";
            };
          "/xaero-sync-config.json";
      };
      modules = [
        ./home-manager.nix
        {
          options = {
            assertions = lib.mkOption {
              type = lib.types.listOf lib.types.attrs;
              default = [ ];
            };
            home = lib.mkOption { type = lib.types.attrs; };
            systemd = lib.mkOption { type = lib.types.attrs; };
            xdg.stateHome = lib.mkOption {
              type = lib.types.str;
              default = "/home/test/.local/state";
            };
          };
          config.services.xaero-sync = lib.recursiveUpdate {
            enable = true;
            package = pkgs.hello;
            instances = {
              a = "/games/a";
              b = "/other/b";
            };
            groups.main = {
              instances = [
                "a"
                "b"
              ];
              worldMap.conflictPolicy = "newest-wins";
            };
          } settings;
        }
      ];
    }).config;
  valid = config: lib.all (assertion: assertion.assertion) (evaluate config).assertions;
  tests = {
    staticManifest = builtins.deepSeq (evaluate { }).systemd true;
    staticValid = valid { };
    registry =
      let
        config = evaluate {
          instances = {
            a = "/games/a";
            b = "/other/b";
          };
          instanceRegistry = "/runtime/instances.json";
        };
        service = config.systemd.user.services.xaero-sync;
      in
      builtins.deepSeq config.systemd (
        service.Unit.ConditionPathExists == "/runtime/instances.json"
        && lib.hasInfix "--instances /runtime/instances.json" service.Service.ExecStart
      );
    missingMember = !(valid { groups.main.instances = [ "unknown" ]; });
    pendingRegistryMember = valid {
      instanceRegistry = "/runtime/instances.json";
      groups.main.instances = [ "unknown" ];
    };
    repeatedMember = !(valid { groups.other.instances = [ "a" ]; });
    repeatedWithinGroup =
      !(valid {
        groups.main.instances = [
          "a"
          "a"
        ];
      });
    invalidGroup = !(valid { groups."../outside".instances = [ ]; });
    invalidID = !(valid { instances.".." = "/games/a"; });
    relativeInstance = !(valid { instances.a = "relative"; });
    relativeRegistry = !(valid { instanceRegistry = "relative"; });
    relativeState = !(valid { stateDirectory = "relative"; });
  };
in
assert lib.all (value: value) (builtins.attrValues tests);
tests
