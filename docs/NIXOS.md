# NixOS

Add Lumo to the existing host flake. Keep the host's own nixpkgs input and hardware configuration. Lumo uses its own pinned toolchain for the package.

```nix
{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  inputs.lumo.url = "github:leichnerm/lumo-rs";

  outputs = { nixpkgs, lumo, ... }: {
    nixosConfigurations.tv = nixpkgs.lib.nixosSystem {
      modules = [
        ./configuration.nix
        lumo.nixosModules.default
        {
          services.lumo = {
            enable = true;
            port = 8080;
            # enableCamera = true; # Grant access to V4L2 devices.
          };
        }
      ];
    };
  };
}
```

Replace `tv` with your host name. From the host flake directory run

```sh
sudo nixos-rebuild switch --flake .#tv
systemctl status lumo
curl -fsS http://127.0.0.1:8080/api/status
journalctl -u lumo -b
```

Open http://127.0.0.1:8080 on the host. For a headless installation use `ssh -L 8080:127.0.0.1:8080 user@tv` and open the same URL locally. The service starts with synthetic input and stores settings in `/var/lib/lumo/config.json`. Its dynamic user has no home directory access. Place local videos in a readable directory such as `/srv/lumo`. The module opens no firewall ports. Control access defaults to loopback.

For Tizen, select the input in Camera and allow the relevant port only on the trusted LAN interface. Replace `enp3s0` with the actual interface name and omit the unused protocol.

```nix
networking.firewall.interfaces.enp3s0 = {
  allowedTCPPorts = [ 19400 ]; # HyperHDR
  allowedUDPPorts = [ 19400 ]; # Lumo UDP
};
```

To upgrade, run `nix flake update lumo` in the host flake and repeat the rebuild. For a standalone build on x86_64 or aarch64 Linux run `nix build github:leichnerm/lumo-rs` and `./result/bin/lumo`. From a checkout run `nix flake check -L` for the NixOS VM test with KVM.
