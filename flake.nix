{
  inputs = {
    flake-utils.url = "github:numtide/flake-utils";
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    naersk = {
      url = "github:nix-community/naersk";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      self,
      flake-utils,
      nixpkgs,
      naersk,
    }:
    flake-utils.lib.eachSystem [ "x86_64-linux" "aarch64-linux" ] (
      system:
      let
        pkgs = (import nixpkgs) {
          inherit system;
        };

        naersk-lib = pkgs.callPackage naersk { };

        xaero-sync = naersk-lib.buildPackage {
          pname = "xaero-sync";
          src = pkgs.lib.cleanSourceWith {
            src = ./.;
            filter =
              path: type:
              !(
                type == "directory"
                && builtins.elem (baseNameOf path) [
                  ".git"
                  ".direnv"
                  "target"
                ]
              );
          };
        };
      in

      {
        packages = {
          inherit xaero-sync;
          default = xaero-sync;
        };

        apps.default = {
          type = "app";
          program = "${xaero-sync}/bin/xaero-sync";
          meta.description = "Synchronize Xaero waypoints and world maps between Minecraft instances";
        };

        devShells.default = pkgs.mkShell {
          packages = [
            pkgs.cargo
            pkgs.rustc
            pkgs.rustfmt
            pkgs.rust-analyzer
          ];
        };
      }
    )
    // {
      homeManagerModules.default =
        { lib, pkgs, ... }:
        {
          imports = [ ./nix/home-manager.nix ];
          services.xaero-sync.package =
            lib.mkDefault
              self.packages.${pkgs.stdenv.hostPlatform.system}.default;
        };
    };
}
