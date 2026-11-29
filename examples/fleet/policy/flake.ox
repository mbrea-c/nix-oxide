{
  description = "A reusable SSH policy";
  outputs = (inputs) => let
    ssh = import ./ssh.ox;
  in {
    lib.ssh = ssh;
    nixosModules.default = ssh({
      port = 22;
      enabled = true;
    });
  };
}
