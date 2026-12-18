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

Open http://127.0.0.1:8080 on the host. For a headless installation use `ssh -L 8080:127.0.0.1:8080 user@tv` and open the same URL locally. The service starts with synthetic input and stores settings in `/var/lib/lumo/config.json`. Its dynamic user has no home directory access. Place local videos in a readable directory such as `/srv/lumo`. By default the module opens the control port and listens on all IPv4 interfaces, including on upgrades from a saved loopback address. Open `http://<server-private-ip>:8080` from the LAN. Anyone on a connected private network can see previews and control lamps by default. Use `services.lumo.lan = false;` for loopback only or `services.lumo.openFirewall = false;` to manage firewall rules yourself.

To require a password, set `services.lumo.environmentFile = "/etc/lumo/environment";` and create the root-only file before rebuilding. Use a password of at least 12 bytes. LAN traffic uses plain HTTP.

```sh
sudo install -d -m 700 /etc/lumo
hash=$(nix run github:leichnerm/lumo-rs -- hash-password) &&
  printf 'LUMO_PASSWORD_HASH=%s\n' "$hash" | sudo sh -c 'umask 077; cat > /etc/lumo/environment'
```


For Tizen, select the input in Camera and allow the relevant port only on the trusted LAN interface. Replace `enp3s0` with the actual interface name and omit the unused protocol.

```nix
networking.firewall.interfaces.enp3s0 = {
  allowedTCPPorts = [ 19400 ]; # HyperHDR
  allowedUDPPorts = [ 19400 ]; # Lumo UDP
};
```

To upgrade, run `nix flake update lumo` in the host flake and repeat the rebuild. For a standalone build on x86_64 or aarch64 Linux run `nix build github:leichnerm/lumo-rs` and `./result/bin/lumo`. From a checkout run `nix flake check -L` for the NixOS VM test with KVM.

## Matter and Home Assistant

Enable [Matter over IP](../README.md#matter-over-ip-experimental) on a trusted
network with IPv6 and multicast DNS. The service uses the built-in Linux
responder. Matter network access is independent of the web listener.

```nix
services.lumo.matter = {
  enable = true;
  pair = false; # Open the window from Devices → Integrations → Matter
};
networking.firewall.interfaces.enp3s0.allowedUDPPorts = [ 5353 5540 ];
```

Replace `enp3s0` with the LAN interface. Alternatively set
`services.lumo.matter.openFirewall = true;` to allow both ports on every
interface. After rebuilding, open Devices → Integrations → Matter. Choose
lights and open pairing there. Saved web preferences override the initial
enable setting. For CLI-only commissioning set `pair = true;` and open
the local pairing page within five minutes of service start. For a
headless host, run the following from the computer with the browser, using
an SSH account with permission to read the file through sudo.

```sh
page=$(mktemp -d)/pair.html
ssh user@tv 'sudo -n cat /var/lib/lumo/config.json.matter/pair.html' > "$page" &&
  printf 'Open file://%s\n' "$page"
```

Scan the page in Home Assistant and delete the local copy. Set
`services.lumo.matter.pair = false;` and rebuild. Leaving it enabled opens
a new window on every unpaired start. A paired node reuses its saved fabrics.
Keep `/var/lib/lumo/config.json.matter` private and persistent. Never place
its contents in the Nix store. If pairing expires, restart the service with
the pairing option enabled. Check `journalctl -u lumo -b` for adapter errors.
