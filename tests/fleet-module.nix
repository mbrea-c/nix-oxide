{ pkgs, service }:
let
  inherit (pkgs) lib;
  evaluated = lib.evalModules {
    specialArgs = { inherit pkgs; };
    modules = [
      service
      ({ lib, ... }: {
        options.services.openssh.ports = lib.mkOption { type = lib.types.listOf lib.types.int; };
        options.environment.systemPackages = lib.mkOption { type = lib.types.listOf lib.types.package; };
        config.services.openssh.ports = lib.mkBefore [ 22 ];
      })
    ];
  };
in
assert evaluated.config.services.openssh.ports == [ 22 2222 ];
assert map toString evaluated.config.environment.systemPackages == [ (toString pkgs.openssh) ];
true
