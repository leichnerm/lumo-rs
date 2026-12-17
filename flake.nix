{
  description = "Lumo ambient lighting service";
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      forLinux = nixpkgs.lib.genAttrs [ "x86_64-linux" "aarch64-linux" ];
    in {
      packages = forLinux (system: rec {
        lumo = nixpkgs.legacyPackages.${system}.callPackage ./nix/package.nix { };
        default = lumo;
      });

      nixosModules.default = import ./nix/module.nix self;
      checks = forLinux (system: {
        service = import ./nix/test.nix {
          pkgs = nixpkgs.legacyPackages.${system};
          module = self.nixosModules.default;
        };
      });
    };
}
