{
  description = "Keyboard-driven single-panel file manager for the terminal";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "x86_64-darwin"
        "aarch64-darwin"
      ];
      forAll = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
      cargo = fromTOML (builtins.readFile ./Cargo.toml);
    in
    {
      packages = forAll (pkgs: rec {
        lazyfile = pkgs.rustPlatform.buildRustPackage {
          pname = "lazyfile";
          inherit (cargo.package) version;
          src = self;
          cargoLock.lockFile = ./Cargo.lock;
          # the tests work in temporary folders and run commands through sh
          nativeCheckInputs = [ pkgs.bash ];
          meta = {
            inherit (cargo.package) description;
            homepage = "https://github.com/pixtur/lazyfile";
            license = pkgs.lib.licenses.mit;
            mainProgram = "lazyfile";
            platforms = systems;
          };
        };
        default = lazyfile;
      });

      apps = forAll (pkgs: {
        default = {
          type = "app";
          program = "${self.packages.${pkgs.system}.default}/bin/lazyfile";
        };
      });

      devShells = forAll (pkgs: {
        default = pkgs.mkShell {
          packages = with pkgs; [
            cargo
            rustc
            clippy
            rustfmt
          ];
        };
      });
    };
}
