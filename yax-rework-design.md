# Yax design notes

**1 December 2026 · Working proposal for Ox (`mbrea-c/nix-oxide`)**

The goal is to share named types and check calls across flake boundaries while
letting authors keep only source files and a lockfile in Git. A Nix user should
still be able to consume an ordinary published flake. **Yax** is the current
favorite name, pronounced *yaks*. The proposed CLI is `yax`, the extension is
`.yax`, and the native manifest and entry point is `package.yax`. Examples below
use that spelling to make the proposal concrete. The reviewed prototype uses
`ox` and `.ox`.
[Reviewed revision](https://github.com/mbrea-c/nix-oxide/tree/9a5606d202c033c37b8202f219b3de88e20a411a)

## Required dependency directions

All three paths must work. Flake export is a publisher option. A native Yax
consumer can depend directly on a source-only Yax package.

An input with an omitted `kind` is a native Yax package. Set `kind = "flake"` to
consume a Nix flake.

| Consumer → provider | What the consumer references             | Required behavior                                                                                                                                                                                                                                 |
| ------------------- | ---------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Yax → Yax           | The provider’s Yax source                | Resolve the package through the root `yax.lock`, load its public interface, and type-check the caller. This must work when the provider has never exported a Nix flake.                                                                           |
| Yax → Nix flake     | An ordinary flake reference              | Resolve the flake through Nix and expose its outputs to Yax. Outputs enter as `Dyn` by default. A cast can check a value on demand, or trusted declarations can describe a chosen API. Honor the flake’s input graph and explicit root overrides. |
| Nix flake → Yax     | An optional flake export of the provider | Publish a Nix-consumable artifact with a `flake.nix` and the advertised outputs. A downstream `flake.nix` can declare it as an ordinary input, lock it, and use it with only Nix installed.                                                       |

An export must account for the provider’s transitive dependencies. If `policy`
depends on a source-only Yax package, the exporter can include its compiled Nix
in the artifact or reference a pinned, published Nix-consumable artifact. An
author’s local store path alone cannot serve as a portable release. Native Nix
inputs can stay ordinary flake inputs, with the exported lock graph reflecting
the selected bindings.

## What changes for a fleet author

In the prototype, the policy flake declares `SshOptions`, and the fleet
independently declares a structurally equivalent `Host`. The fleet can check its
handwritten Nix inventory against `Host`, but `policy.lib.ssh` arrives through a
flake input as `Dyn`. With a typed policy input, the fleet could import the
policy’s contract directly.
[Fleet today](https://github.com/mbrea-c/nix-oxide/blob/9a5606d/examples/fleet/flake.ox)
·
[Policy today](https://github.com/mbrea-c/nix-oxide/blob/9a5606d/examples/fleet/policy/ssh.ox)

```text
# fleet/package.yax
# Proposed Yax package syntax. The input URLs are illustrative.
import type { SshOptions } from input::policy::contracts::ssh;

{
  package.name = "fleet";
  package.version = "0.2.0";

  inputs.policy = {
    git = "https://git.example.org/infra/ssh-policy.git";
    version = "^1.4";
  };

  inputs.inventory = {
    kind = "flake";
    url = "github:example/fleet-inventory";
  };

  export.flake = true;

  outputs = { policy, inventory, ... } => let
    laptop = inventory.lib.laptop as SshOptions;
  in {
    nixosModules.default = policy.lib.ssh(laptop);
  };
}
```

The cast checks dynamic inventory fields as they are demanded. The import also
brings the provider’s output signatures into the checker. If the author writes
`policy.lib.ssh({ enabled = true; port = "2222"; })`, the checker can point at
`"2222"` in the fleet source and report that `port` requires an `Int`. It can do
this before Nix evaluates either flake’s outputs.

## Gradual typing and Nix contracts

- A local value import already carries its inferred type. A handwritten `.nix`
  import enters as `Dyn`. Reusable structural interfaces, open records and
  explicit casts such as `value as SshOptions` let authors type the parts they
  use. A record with extra fields can satisfy the same interface.
- A signature is a conditional guarantee. For `args@{ port: Int } => args.port`,
  the caller supplies an integer `port` and the result is an integer. The alias
  can retain its typed field. A handwritten caller supplying a string violates
  the precondition. Whether a particular access also performs a runtime check is
  a boundary-enforcement decision.
- Preserve Nix laziness when emitting checks. Reading one field or list element
  should force only the data needed for that access. Diagnostics should point to
  the originating source. Native named arguments should stay usable by Nix
  module evaluation and `callPackage`.
- The prototype infers expression and return types and gives unannotated
  function parameters type `Dyn`. Broader parameter inference was an early idea
  and remains a separate design choice. A future NixOS option schema could
  support static diagnostics on output option names and values as well. The SSH
  example above checks the policy’s declared function contract.
- For `pkgs`, `lib` or `config`, a consumer can describe just the fields it
  uses. Trusted signatures for handwritten Nix functions can be tested against a
  pinned nixpkgs revision. A practical integration example would call
  `lib.mkIf`, share `pkgs`, and compose the generated module with a handwritten
  module.

Early syntax sketches used a dedicated `module`/`config` form and
`check::<T>(value)`. The examples here follow the prototype’s `{ ... } =>`
functions, dotted option assignments and `value as T` casts. The Rust influence
in the proposed changes is the nested module tree and its visibility rules.

## Local modules and type imports

Use a small Rust-style module tree. `mod` declares a child, `pub` exposes it,
and a type-only file can end after its declarations. The namespace comes from
the module tree, so the interface author writes the short name once.

```text
# policy/package.yax
pub mod contracts;
# The ordinary flake expression follows.

# policy/contracts.yax
pub mod ssh;

# policy/contracts/ssh.yax
pub interface SshOptions {
  enabled: Bool;
  port: Int;
}
```

| Proposed spelling                                                | Meaning                                                       |
| ---------------------------------------------------------------- | ------------------------------------------------------------- |
| `import type { SshOptions } from pkg::contracts::ssh;`           | Resolve it through the current package’s module tree.         |
| `import type { SshOptions } from input::policy::contracts::ssh;` | Resolve a public type from the Yax dependency named `policy`. |
| `import ./settings.nix`                                          | Import a Nix value in an expression.                          |

The source after `from` is a module path. A local file participates in type
imports through a `mod` declaration in its parent module. The compiler resolves
the module and checks visibility before bringing the selected type names into
scope. `import type` is a compile-time declaration. It can supply the shape used
to emit a cast check. A type-only module adds no runtime Nix import. Public
re-exports could let a publisher offer a shorter, stable name while reorganizing
its files. Their exact spelling is open. For interfaces with default methods,
the proposed distinction is that a type import exposes the structural contract
and a constructor exported as a value supplies the default implementations.

## Package-root paths

`pkg::` starts a module path. `pkg/` starts a filesystem path literal. Use
filesystem paths for ordinary values and value imports. Type imports use module
paths.

```text
# policy/hosts/laptop.yax
let
  defaults = import pkg/config/defaults.nix;
in {
  settings = defaults;
  icon = pkg/assets/laptop.svg;
}
```

Resolve a package-root path against the directory containing the owning
`package.yax` manifest. A nested policy package therefore keeps its own root
when consumed by the fleet. Emitting a sibling `hosts/laptop.nix` produces
`../config/defaults.nix` and `../assets/laptop.svg`. Emitting elsewhere with
`-o` rebases both paths. Quoting `"pkg/assets/laptop.svg"` produces a string.

## Cross-flake static analysis

1. **Identify the dependency once.** The package manifest already declares
   `inputs.policy`. The contextual namespace root `input::` refers to that
   declaration and the consumer’s resolved dependency graph. The type import
   itself requests the API, so a separate `extern input policy` declaration
   would duplicate it.
1. **Publish types and values together.** A versioned interface artifact should
   describe public module paths, named types and selected output signatures such
   as `lib.ssh: SshOptions -> SshModule`. Here `SshModule` stands for the
   policy’s declared output shape. The producer checks its implementation
   against the signature. A concrete result coming from `Dyn` needs an explicit
   checked conversion or a deliberately trusted declaration. A handwritten Nix
   provider could supply trusted declarations for the surface it wants to
   expose.
1. **Read the API from the selected source.** Resolve the input using the
   consuming root’s lock graph. Load the interface produced from that source, or
   derive it from source during preparation. An explicit type import with a
   missing interface or public name should produce a diagnostic at the import
   site. Untyped flake inputs can still supply dynamic values. The CLI and
   language server should use the same resolution and expose the same
   signatures.
1. **Account for transitive overrides.** Suppose `policy` calls
   `helpers.lib.parse` and the fleet redirects `policy.inputs.helpers` using
   `follows`. Record the signature that `policy` requires and check it against
   the provider selected by the fleet. This permits a compatible replacement and
   identifies which signature an incompatible replacement broke. The consumer’s
   graph matters even if the revision of `policy` itself stays fixed.
   [Nix flake inputs and lock files](https://nix.dev/manual/nix/stable/command-ref/new-cli/nix3-flake.html)

The artifact was called `flake.oxi` in the Ox sketch. Its final name and
encoding are open. So is the opt-in for a consumer that calls typed outputs
without explicitly importing any named types.

## Source-only projects and plain Nix distribution

The existing `ox flake-ref` snapshots a local tree, compiles its included Ox
sources and returns a prepared Nix store reference. Extend that workflow to
dependencies whose published source contains only Yax. Keep generated
`flake.nix` and interface metadata in the prepared artifact or compiler cache.
This lets the author review source and lockfile changes in Git, and lets a
Nix-only consumer use a prepared release, such as a flake tarball. A direct
ordinary Nix flake reference requires a `flake.nix` in the referenced flake
root.
[Prototype workflow](https://github.com/mbrea-c/nix-oxide/blob/9a5606d/README.md#source-only-flakes)
·
[Nix flake reference](https://nix.dev/manual/nix/stable/command-ref/new-cli/nix3-flake.html)

The alternative publishing workflow is to commit generated files so a plain Nix
client can consume the repository’s Git URL directly. In that workflow,
extending `compile --check` to verify both Nix output and interface metadata
would catch stale artifacts before publication.

Dependency discovery must happen early enough to check `outputs`. Nix can fetch
a source-only repository as a raw input with `flake = false`. Yax then has to
read that repository’s source-level input declarations, discover transitive
dependencies, resolve public interfaces and prepare the corresponding ordinary
Nix flakes. Fetching a single raw tree solves only the first step.

## Proposed native resolver and lock

With graph-wide dependency resolution in scope, the current proposal is for Yax
to own `yax.lock`. A Git origin and optional package subdirectory identify a
package. The name in `inputs` is the local alias. Each manifest supplies the
origins of its dependencies, so a resolver can start with a URL, discover
transitive requirements, and use release tags for optional SemVer. Revision pins
and tracked branches also work for unversioned projects. A catalogue for
searching by name can be introduced independently.
[Swift Package Manager source dependencies](https://docs.swift.org/package-manager/PackageDescription/PackageDescription.html#package-dependency)

Record selected revisions, source hashes and input bindings. Reuse a selected
Yax version when all applicable requirements agree. Allow incompatible versions
for private dependencies. For an input the root explicitly marks as shared,
report the conflicting dependency paths. A fetched source can be shared across
multiple bindings, while an evaluated package instance depends on both its
source and its resolved inputs.

The authoring lock drives native checks and builds. The optional flake exporter
translates the selected graph into ordinary Nix artifacts and flake pins. An
update can recheck the fleet’s use of changed provider signatures and identify
affected call sites. Manifest syntax, resolver policy details and the export
command spelling are still proposals.

## Prototype milestones

1. Move `SshOptions` into a local type module. Check local and dependency module
   paths, nested public namespaces, visibility and type-only code generation.
   Verify that a filesystem path in a type import receives a diagnostic and that
   a relative value import still works.
1. Exercise `pkg/` inside a nested policy package, both with sibling output and
   with `-o`. Verify the resulting Nix still points at the intended files.
1. Have the fleet import `SshOptions` from its pinned policy. Check a valid
   call, a mistyped literal, a missing export and a policy update that changes
   the signature. Check editor diagnostics against the same examples.
1. Replace a transitive helper through `follows`. Accept a replacement
   satisfying the required signature and report the incompatible one at the
   relevant dependency or use site.
1. Test a diamond dependency with compatible version ranges, then introduce an
   incompatible requirement on a shared input. Verify unification in the first
   case and both dependency paths in the second.
1. Test all three dependency directions in one fixture. A plain Nix flake
   imports an exported Yax service. The service uses a source-only Yax policy
   and an ordinary Nix inventory flake. First check the native service without
   exporting the policy. Then evaluate the exported service from a clean
   Nix-only consumer, including a module-system integration case.

**Naming decision pending.** Yax is the preferred candidate so far. It keeps the
short animal name, final *x* and three-letter extension. Ox already names a
programming language using `.ox`, and nixpkgs ships an `ox` editor binary. YaX
also has an existing use as a TeX package. The naming choice and any migration
of existing `.ox` projects can be decided independently of the module and
packaging work. [Ox language manual](https://oxrun.dev/doc/Ox.pdf) ·
[nixpkgs editor package](https://github.com/NixOS/nixpkgs/blob/master/pkgs/by-name/ox/ox/package.nix)
· [YaX on CTAN](https://ctan.org/pkg/yax)
