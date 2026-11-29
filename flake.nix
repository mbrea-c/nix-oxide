{
  description = "A typed configuration language and language server for Nix";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      inherit (nixpkgs) lib;
      forSystems = lib.genAttrs [ "x86_64-linux" "aarch64-linux" "aarch64-darwin" ];
      manifest = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).package;
    in {
      packages = forSystems (system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          package = pkgs.rustPlatform.buildRustPackage {
            pname = manifest.name;
            inherit (manifest) version;
            src = lib.fileset.toSource {
              root = ./.;
              fileset = lib.fileset.unions [ ./Cargo.toml ./Cargo.lock ./src ./tests ./examples ];
            };
            cargoLock.lockFile = ./Cargo.lock;
            nativeCheckInputs = [ pkgs.nix pkgs.git ];
            preCheck = ''
              export NIX_REMOTE="local?root=$TMPDIR/test-store"
              export XDG_CACHE_HOME="$TMPDIR/cache"
              nix-store --init
            '';
            meta.mainProgram = "ox";
          };
        in {
          default = package;
          nix-oxide = package;
          tree-sitter-ox = pkgs.tree-sitter.buildGrammar {
            language = "ox";
            inherit (manifest) version;
            src = ./tree-sitter-ox;
            generate = true;
            doCheck = true;
            checkPhase = ''
              runHook preCheck
              export XDG_CACHE_HOME="$TMPDIR/cache"
              tree-sitter test
              runHook postCheck
            '';
          };
        });

      checks = forSystems (system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          packages = self.packages.${system};
          grammarPlugin = pkgs.neovimUtils.grammarToPlugin packages.tree-sitter-ox;
        in {
          inherit (packages) nix-oxide tree-sitter-ox;
          neovim-ox = pkgs.runCommand "check-neovim-ox" { } ''
            export HOME="$TMPDIR"
            ${pkgs.neovim-unwrapped}/bin/nvim --headless -u NONE \
              -l ${./tree-sitter-ox/test/neovim.lua} ${grammarPlugin} ${./examples}
            touch "$out"
          '';
        });

      devShells = forSystems (system:
        let pkgs = nixpkgs.legacyPackages.${system}; in {
          default = pkgs.mkShell {
            packages = with pkgs; [ cargo rustc rustfmt clippy nix nodejs tree-sitter ];
          };
        });
    };
}
