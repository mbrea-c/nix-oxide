# Local flake inputs keep the whole example usable offline.
interface Host {
  port: Int;
  enabled: Bool;
}

{
  description = "Laptop configuration";
  inputs.inventory.url = "path:./inventory";
  inputs.policy.url = "path:./policy";
  outputs = ({ inventory, policy, ... }) => let
    laptop = inventory.lib.laptop as Host;
  in {
    nixosModules.default = policy.lib.ssh(laptop);
  };
}
