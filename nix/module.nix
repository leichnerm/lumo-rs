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
    enableCamera = lib.mkEnableOption "access to V4L2 devices via the video group";
  };

  config = lib.mkIf cfg.enable {
    networking.firewall.allowedTCPPorts = lib.optional (cfg.lan && cfg.openFirewall) cfg.port;
    systemd.services.lumo = {
      description = "Lumo ambient lighting";
      wantedBy = [ "multi-user.target" ];
      after = [ "network.target" ];
      serviceConfig = {
        ExecStart = "${lib.getExe cfg.package} --config /var/lib/lumo/config.json --port ${toString cfg.port} --bind ${if cfg.lan then "0.0.0.0" else "127.0.0.1"}";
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
