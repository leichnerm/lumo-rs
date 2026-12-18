{ pkgs, module }:
pkgs.testers.runNixOSTest {
  name = "lumo";
  nodes.client = {
    environment.systemPackages = [ pkgs.curl pkgs.avahi ];
    services.avahi.enable = true;
  };
  nodes.machine = {
    imports = [ module ];
    services.lumo = {
      enable = true;
      port = 8091;
      matter = { enable = true; pair = true; openFirewall = true; };
    };
    environment.systemPackages = [ pkgs.curl ];
  };
  testScript = ''
    start_all()
    machine.wait_for_unit("lumo.service")
    machine.wait_until_succeeds("curl -fsS http://127.0.0.1:8091/api/status")
    machine.succeed("curl -fsS http://127.0.0.1:8091/ | grep /assets/")
    client.wait_until_succeeds("curl -fsS http://$(getent ahostsv4 machine | head -1 | cut -d' ' -f1):8091/api/status")
    machine.succeed("test -s /var/lib/lumo/config.json")
    state = "/var/lib/lumo/config.json.matter"
    machine.wait_until_succeeds(f"test -s {state}/pair.html")
    machine.succeed(f"test $(stat -c %a {state}) = 700")
    machine.succeed(f"test $(stat -c %a {state}/pair.html) = 600")
    machine.wait_until_succeeds("ss -uln | grep ':5540 '")
    client.wait_until_succeeds("avahi-browse -rt _matterc._udp | grep 5540")
    serial = machine.succeed(f"cat {state}/serial")
    machine.succeed("systemctl restart lumo")
    machine.wait_until_succeeds(f"test -s {state}/pair.html")
    assert machine.succeed(f"cat {state}/serial") == serial
    machine.wait_until_succeeds("curl -fsS http://127.0.0.1:8091/api/status")
  '';
}
