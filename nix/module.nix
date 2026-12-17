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
      description = "HTTP control port. LAN access is configured in Lumo.";
    };
    enableCamera = lib.mkEnableOption "access to V4L2 devices via the video group";
  };

  config = lib.mkIf cfg.enable {
    systemd.services.lumo = {
      description = "Lumo ambient lighting";
      wantedBy = [ "multi-user.target" ];
      after = [ "network.target" ];
      serviceConfig = {
        ExecStart = "${lib.getExe cfg.package} --config /var/lib/lumo/config.json --port ${toString cfg.port}";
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
