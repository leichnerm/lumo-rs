self:
{ config, lib, pkgs, ... }:
let
  cfg = config.services.lumo;
in {
  options.services.lumo = {
    enable = lib.mkEnableOption "Lumo ambient lighting";
    package = lib.mkOption {
      type = lib.types.package;
      default = self.packages.${pkgs.stdenv.hostPlatform.system}.lumo;
      defaultText = lib.literalExpression "lumo.packages.<system>.lumo";
      description = "Lumo executable with embedded web assets.";
    };
    port = lib.mkOption {
      type = lib.types.port;
      default = 8080;
      description = "HTTP control port.";
    };
    lan = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = "Allow private LAN clients to control Lumo and view previews.";
    };
    openFirewall = lib.mkOption {
      type = lib.types.bool;
      default = cfg.lan;
      defaultText = lib.literalExpression "config.services.lumo.lan";
      description = "Open the HTTP port in the firewall.";
    };
    environmentFile = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      description = "Optional systemd environment file containing LUMO_PASSWORD_HASH.";
    };
    matter = {
      enable = lib.mkEnableOption "experimental Matter over IP";
      pair = lib.mkEnableOption "a five-minute commissioning window on unpaired starts";
      openFirewall = lib.mkEnableOption "UDP 5353 and 5540 for Matter";
    };
    enableCamera = lib.mkEnableOption "access to V4L2 devices via the video group";
  };

  config = lib.mkIf cfg.enable {
    assertions = [{
      assertion = !cfg.matter.pair || cfg.matter.enable;
      message = "services.lumo.matter.pair requires services.lumo.matter.enable";
    }];
    networking.firewall.allowedUDPPorts =
      lib.optionals (cfg.matter.enable && cfg.matter.openFirewall) [ 5353 5540 ];
    networking.firewall.allowedTCPPorts = lib.optional (cfg.lan && cfg.openFirewall) cfg.port;
    systemd.services.lumo = {
      description = "Lumo ambient lighting";
      wantedBy = [ "multi-user.target" ];
      after = [ "network.target" ] ++ lib.optional cfg.matter.enable "network-online.target";
      wants = lib.optional cfg.matter.enable "network-online.target";
      serviceConfig = {
        ExecStart = "${lib.getExe cfg.package} --config /var/lib/lumo/config.json --port ${toString cfg.port} --bind ${if cfg.lan then "0.0.0.0" else "127.0.0.1"}"
          + lib.optionalString cfg.matter.enable (if cfg.matter.pair then " --matter-pair" else " --matter");
        EnvironmentFile = lib.mkIf (cfg.environmentFile != null) cfg.environmentFile;
        DynamicUser = true;
        StateDirectory = "lumo";
        StateDirectoryMode = "0700";
        WorkingDirectory = "/var/lib/lumo";
        UMask = "0077";
        Restart = "on-failure";
        RestartSec = 5;
        PrivateTmp = true;
        PrivateDevices = !cfg.enableCamera;
        SupplementaryGroups = lib.optional cfg.enableCamera "video";
        NoNewPrivileges = true;
        ProtectHome = true;
        ProtectSystem = "strict";
      };
    };
  };
}
