# nix-oxide

Write a configuration in `.ox`, check its types, and compile it to ordinary Nix.
You can use a single generated file in an existing configuration or publish a
complete flake. Consumers of the generated files only need Nix.

## Install or develop with Nix

From this checkout, `nix build` builds the CLI and LSP, and
`nix run . -- --help` runs the CLI. Use `nix develop` for Cargo, rustc, rustfmt,
Clippy, and Nix. With direnv’s shell hook enabled, run `direnv allow` once to
activate that shell when you enter the project.

For a local checkout at `~/src/nix-oxide`, add this input to your dotfiles’
`flake.nix`. Adjust the absolute path for your account. A published Git flake
URL can replace the local path.

```nix
inputs.nix-oxide = {
  url = "path:/home/manuel/src/nix-oxide";
  inputs.nixpkgs.follows = "nixpkgs";
};
```

In a Home Manager module with `inputs` and `pkgs` in scope, add the package to `home.packages`.

```nix
home.packages = [ inputs.nix-oxide.packages.${pkgs.stdenv.hostPlatform.system}.default ];
```

The same package can go in `environment.systemPackages` on NixOS. When you
update the local compiler, refresh the consumer’s lock with
`nix flake update nix-oxide`. For a committed local checkout,
`git+file:///home/manuel/src/nix-oxide` restricts the input to Git source files.

## Try the fleet example

From the repository root, run these commands with Rust and Cargo installed.

```sh
cargo build --locked
target/debug/ox check examples/fleet/policy/ssh.ox
target/debug/ox compile examples/fleet/policy/flake.ox
target/debug/ox compile examples/fleet/flake.ox
nix --extra-experimental-features 'nix-command flakes' eval --offline --json \
  'path:./examples/fleet#nixosModules.default.services.openssh'
```

The result is `{"enable":true,"ports":[2222]}`. The fleet combines an inventory
published by a hand-written Nix flake with an SSH policy published by an Oxide
flake. Both inputs are local, so running the flake uses no network.
[Fleet configuration](examples/fleet/flake.ox) ·
[Nix inventory](examples/fleet/inventory/flake.nix) ·
[SSH policy](examples/fleet/policy/ssh.ox)

For a single-file migration, try the legacy example. It imports settings from a
hand-written Nix file, checks the port, and adds an offset.

```sh
target/debug/ox compile examples/legacy/service.ox
nix-instantiate --eval --strict --json examples/legacy/service.nix
```

## Writing Oxide

A file contains zero or more type declarations followed by one value expression.
Importing the file gives you that value. For example, this file exports a
function.

```text
interface Options {
  enabled: Bool;
  port: Int;
}

options: Options => {
  services.openssh.enable = options.enabled;
  services.openssh.ports = [options.port];
}
```

- **Types.** Use `Bool`, `Int` (signed 64-bit), `String`, `Path`, `Dyn`,
  `List<T>`, and structural records. A record annotation describes required
  fields and accepts extra fields. Declare named record shapes with `interface`.
  Use `type` to alias existing types, as in `type Port = Int;`,
  `type Hosts = List<Host>;`, or `type View = Named & Ports;`. Aliases are
  file-local and can refer to later declarations.
- **Values.** Use records with dotted or quoted keys, comma-separated lists,
  relative paths, integer addition, and `if … then … else …`. Use `#` for line comments and `/* … */` for block comments.
- **Strings.** `"hello ${name}"` interpolates an Ox expression. Double-quoted strings
  accept JSON escapes and `\${name}` produces literal `${name}`. Indented multiline
  strings use Nix's `'' … ''` delimiters and indentation rules. Within them,
  `''${HOME}` passes a literal shell expansion through to the script. Interpolating
  a path or derivation retains its Nix store context. Quoted attribute names are static.
- **Functions and bindings.** Write `x => x` or `x: Int => x + 1` and call it with
  `f(41)`. Parentheses around a single parameter are optional, and the formatter
  omits them. Use parentheses for two or more positional parameters. Write `(x: Int, y: Int) => x + y` for a curried function.
  Both `f(x, y)` and `f(x)(y)` apply two arguments, and `f(x)` can be
  passed around as a partial application. The checker infers return types. An unannotated parameter has type
  `Dyn`. Names in a `let … in …` group share a scope and can be referenced
  before their definition. This version diagnoses cycles in bindings, aliases,
  and Oxide imports.
- **Named arguments.** `{ lib, port: Int ? 22, ... } => body` accepts a
  single attribute set. Fields are required unless they have a `?` default.
  Omit `...` to reject extra fields. Defaults are lazy and can refer to other
  parameters. Use `args@{ port ? 22, ... } => body` to also bind the set
  supplied by the caller. Nix's `builtins.functionArgs` sees the field names
  and which have defaults, so module systems and `callPackage` can supply them.
  If an `outputs` pattern would shadow a name the compiler needs, such as
  `builtins`, Ox emits a sibling `flake.ox-outputs.nix`. Publish it with the flake.
- **Search paths.** `<nixpkgs/lib>` resolves when Nix evaluates the result.
  `import <nixpkgs>` imports the resolved Nix expression and has type `Dyn`.
  The standard resolver uses Nix's search path (for example, `-I`).
  A lexical `__findFile` takes precedence and can return any Ox value. A Den
  module can therefore use its injected resolver directly:

  ```text
  { __findFile, ... } => {
    kiln.gaming.includes = [<kiln/amethyst>];
  }
  ```

- **Local imports.** An `import ./ssh.ox` carries its inferred type into the
  importing file. An `import ./settings.nix` has type `Dyn`. Use an expression
  such as `settings.port as Int` to check a dynamic value. The compiler rejects
  a statically known mismatch before it writes output.
- **Lazy checks.** Generated functions check annotated arguments when Nix
  demands them. A record field or list element can be checked individually.
  Reading the SSH port leaves unrelated settings unevaluated.

### Interfaces and methods

An interface describes required fields and methods. Use `extends` for one or
more parent interfaces and `&` when a consumer needs several structural
contracts. An ordinary record can satisfy an interface by its shape.

```text
interface HasPort {
  port: Int;
}

interface PortRange extends HasPort {
  portAt(self, offset: Int): Int = self.port + offset;
}

interface Named {
  name: String;
}

interface Service extends Named, PortRange {}

let
  ssh = Service { name = "ssh"; port = 22; };
  next = s: Named & PortRange => s:portAt(1);
in next(ssh)
```

`Service { ... }` checks the supplied fields, preserves extra fields, and
installs inherited defaults. A signature ending in `;` requires an
implementation. Supply a method with `portAt(self, offset) = ...;` in the
literal. Overrides inherit omitted argument and return types from the
signature. Plain record literals can define methods too. A cast such as
`import ./host.nix as Service` checks the existing value lazily. Default
implementations belong to construction.

| Ox | Meaning | Nix for a variable `a` |
|---|---|---|
| `a.b(p)` | Call the ordinary function attribute | `a.b p` |
| `a:b` | Take the method bound to `a` | `a.__methods.b a` |
| `a:b(p)` | Call that bound method | `a.__methods.b a p` |
| `a::b` | Take the unbound implementation | `a.__methods.b` |
| `a::b(other, p)` | Use the implementation from `a` with `other` as its receiver | `a.__methods.b other p` |

A method and an ordinary field can share a name. Nix code can implement or
consume this same `__methods` attribute set directly. When a method has only
`self`, invoke it with `a:b()`; Ox passes Nix `null` for the empty argument list.

Repeated field requirements and method signatures must agree. A default
inherited twice through a diamond is shared. If two parents supply different
defaults for the same method, supply an explicit implementation in the child
interface or in the constructor. Interfaces and aliases are file-local, and
cyclic type declarations are diagnosed. Compiled values and their method types
can cross local Ox imports.

For an unbound interface method, the receiver must satisfy the declaring
interface. For an anonymous method that reads `self.port`, Ox can infer a
receiver requiring only `port`. This lets an unbound implementation operate
on a plain data record.

The [hosts example](examples/interfaces/hosts.ox) uses both bound and unbound
methods. Run `ox compile examples/interfaces/hosts.ox` and
`nix-instantiate --eval --strict --json examples/interfaces/hosts.nix`.

## Commands

Install `ox` on your path with `cargo install --locked --path .`.

| Command                         | Behavior                                                                                        |
| ------------------------------- | ----------------------------------------------------------------------------------------------- |
| `ox flake-ref [dir]`            | Prepare a complete flake and print a reusable `path:` reference.                                |
| `ox update [input …] [--flake dir]` | Use Nix to update the source checkout’s `flake.lock`.                                        |
| `ox check [file.ox]`            | Check the local import graph and print the inferred type.                                       |
| `ox compile [file.ox]`          | Emit a sibling `.nix` file for the entry point and each imported Oxide source.                  |
| `ox compile file.ox -o out.nix` | Choose the entry point’s output path. References in that file are relative to its new location. |
| `ox compile --check [file.ox]`  | Exit unsuccessfully if any generated file is missing or stale.                                  |
| `ox fmt file.ox …`              | Format one or more sources in place, preserving comments.                                       |
| `ox fmt --check file.ox …`      | Report files that need formatting.                                                              |
| `ox fmt -`                      | Read source on stdin and print formatted source on stdout.                                      |
| `ox lsp`                        | Run the language server over stdio.                                                             |

### Source-only flakes

Keep `flake.ox` and `flake.lock` in the checkout. From that directory:

```sh
ox update nixpkgs                    # omit the input name to update them all
ref=$(ox flake-ref)
nix flake show "$ref"
nix build "$ref#hello"
nixos-rebuild build --flake "$ref#laptop"
```

`ox flake-ref` snapshots tracked files and non-ignored new files, including
working-tree edits, native Nix and other assets. In a plain directory it also
honors Git ignore rules. Keep local inputs and symlink targets inside the
snapshot. It compiles every included `.ox`, so directory-discovered modules
and relative input flakes work. Git and Nix must be on `PATH`.

The reference points into the Nix store. Ox keeps a GC root under
`$XDG_CACHE_HOME/ox/flakes` (usually `~/.cache/ox/flakes`), keyed by the
source snapshot, including its lockfile, and the compiler binary. Running
`ox flake-ref` after an edit gives you the current reference. Removing its GC
root allows Nix to collect an old tree. Use `ox update` to write a lockfile
back to the checkout.

For a published repository that downstream users consume directly by Git URL,
`ox compile` still emits a normal `flake.nix` and its imports. In this prototype all
**flake inputs** enter the language as `Dyn`, including inputs produced by
another Oxide project. Static type sharing currently works between local `.ox`
file imports.

## Editor support

Associate `*.ox` with the language ID `nix-oxide` and configure a stdio language
server with the command `["ox", "lsp"]`. The server provides semantic
highlighting, publishes parse and type diagnostics, shows inferred expression
types on hover, and supports document formatting. It checks unsaved buffers,
including imports open in the same editor. Both formatters default to 120
display columns. For 80 columns, use `ox fmt --max-width 80` and set the
server command to `["ox", "lsp", "--max-width", "80"]`. A wrapped parameter
or argument list puts each item on its own line. List literals use `[a, b]` on
one line and a trailing comma after the last item when printed vertically.
The parser accepts either spelling. A single-field attribute set prints as
`{ host = host; }` when it fits. Comments inside the set and multiline field
values keep it expanded. A single token, such as a
string literal, can exceed the limit. Whitespace between tokens is optional
where the tokens can still be distinguished.

For Neovim 0.11 or later, add this to your Lua configuration after installing
the binary.

```lua
vim.filetype.add({ extension = { ox = "nix-oxide" } })
vim.lsp.config("nix_oxide", {
  cmd = { "ox", "lsp" },
  filetypes = { "nix-oxide" },
})
vim.lsp.enable("nix_oxide")
```

Neovim requests semantic tokens when the server attaches. Its colorscheme
supplies the colors for keywords, types, parameters, functions, properties,
literals, comments, and operators. This works without a Tree-sitter parser. Run
`:Inspect` on a token to see its `@lsp.type.*` highlight group.

Use `K` over an expression to see its type and `:lua vim.lsp.buf.format()` to
format the current buffer.
[Neovim LSP documentation](https://neovim.io/doc/user/lsp/)

### Tree-sitter in Neovim

The flake exports `packages.${system}.tree-sitter-ox`, a parser with highlight
and fold queries. The parser name is `ox` and the Neovim filetype is
`nix-oxide`. In a Nixvim module with the `nix-oxide` flake input in scope:

```nix
{ config, pkgs, ... }:
{
  filetype.extension.ox = "nix-oxide";
  plugins.treesitter = {
    enable = true;
    grammarPackages = config.plugins.treesitter.package.allGrammars ++ [
      inputs.nix-oxide.packages.${pkgs.stdenv.hostPlatform.system}.tree-sitter-ox
    ];
    languageRegister.ox = "nix-oxide";
    highlight.enable = true;
  };
}
```

Open an `.ox` file and run `:InspectTree` to browse the syntax tree or
`:Inspect` to see the captures under the cursor. Lua in `extraConfigLua` and `__raw`, shell in `script` and build phases, and
Vimscript in `extraConfigVim` are highlighted using the embedded language's parser.
For an arbitrary field, write `value = /* sql */ "select 1";` or put `# sql`
on the line before the string. The corresponding Tree-sitter language must be
installed. Inside `${…}`, highlighting and hover use the Ox expression.

## Testing

```sh
cargo test --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
```

`nix flake check` also runs the Tree-sitter corpus and loads the packaged grammar
and queries in headless Neovim. For grammar development, run `tree-sitter generate`
and `tree-sitter test` in `tree-sitter-ox/` from the dev shell.

The end-to-end suite requires `nix` with flakes support and `nix-instantiate` on
your path. It launches the binary, evaluates generated files with Nix, exercises
all three flake dependency directions offline, and exchanges framed JSON-RPC
messages with a running language server.
