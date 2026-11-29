let
  old = import ./settings.nix;
  port = (old.basePort as Int) + 22;
in {
  services.openssh.enable = true;
  services.openssh.ports = [port];
}
