# Local flake inputs keep the whole example usable offline.
interface Host {
  port: Int;
  enabled: Bool;
}

{
  description = "Laptop configuration";
  inputs.inventory.url = "path:./inventory";
  inputs.policy.url = "path:./policy";
  outputs = (inputs) => let
    laptop = inputs.inventory.lib.laptop as Host;
  in {
    nixosModules.default = inputs.policy.lib.ssh(laptop);
  };
}
