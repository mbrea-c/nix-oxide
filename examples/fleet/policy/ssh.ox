# Build a NixOS module from the subset of SSH settings we use.
interface SshOptions {
  port: Int;
  enabled: Bool;
}

(options: SshOptions) => {
  services.openssh.enable = options.enabled;
  services.openssh.ports = [options.port];
}
