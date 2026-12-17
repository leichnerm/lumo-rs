{ pkgs, module }:
pkgs.testers.runNixOSTest {
  name = "lumo";
  nodes.machine = {
    imports = [ module ];
    services.lumo = {
      enable = true;
      port = 8091;
    };
    environment.systemPackages = [ pkgs.curl ];
  };
  testScript = ''
    machine.wait_for_unit("lumo.service")
    machine.wait_until_succeeds("curl -fsS http://127.0.0.1:8091/api/status")
    machine.succeed("curl -fsS http://127.0.0.1:8091/ | grep /assets/")
    machine.succeed("test -s /var/lib/lumo/config.json")
    machine.succeed("systemctl restart lumo")
    machine.wait_until_succeeds("curl -fsS http://127.0.0.1:8091/api/status")
  '';
}
