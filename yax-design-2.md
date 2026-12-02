# Yax design notes · 2 December 2026

We settled on a common field syntax for attrsets and tagged enum constructors,
and on Rust-style pattern matching. We also propose a way to export types from
auto-discovered files. The examples describe the intended Yax syntax.

## One field syntax

Use `field: value` in attrsets and enum constructors. A bare field name takes
its value from the binding of the same name. Commas separate entries, and a
trailing comma is allowed. `=` introduces a binding, and declarations such as
`import type` end with a semicolon.

```yax
let remote = { url: origin, rev };
let source = Source::Git { url: origin, rev };
```

The same punctuation applies to nested attrsets, dotted keys, and interface
fields.

```yax
pub interface SshOptions {
  enabled: Bool,
  port: Int,
}

{
  services.openssh.enable: true,
  ssh: { enabled: true, port: 2222 },
}
```

## Tagged enums and exhaustive matching

Start with variants that have named fields and variants with no payload.
Construct a variant through its enum name. A payload-free constructor such as
`DeployTarget::Local` stands on its own.

```yax
pub enum DeployTarget {
  Local,
  Ssh { host: String, port: Int },
}

let local = DeployTarget::Local;
let remote = DeployTarget::Ssh { host: "builder", port: 2222 };
```

`match` is an expression. Each arm uses `=>`, the same arrow used for function
bodies. In a pattern, a shorthand field binds its value. Use `..` to ignore the
remaining fields of that variant.

```yax
match target {
  DeployTarget::Local => "localhost",
  DeployTarget::Ssh { host, .. } => host,
}
```

Adding a third variant makes this match incomplete. The checker should point to
the match so the author can decide what the new case means. An explicit `_ => …`
arm opts into one behavior for every remaining case.

**Public Nix representation.** Each constructor emits an ordinary attrset whose
`__tag` field holds the variant name. Handwritten Nix can construct and inspect
variants using the same representation.

```nix
{ __tag = "Local"; }
{ __tag = "Ssh"; host = "builder"; port = 2222; }
```

Only the exact name `__tag` is reserved in enum payloads. For example,
`Source::Release { tag: "v1.4.0" }` compiles to
`{ __tag = "Release"; tag = "v1.4.0"; }`.

Dispatch reads only `__tag`. In the SSH example, reading `host` can leave `port`
unevaluated. Given a typed `DeployTarget`, the checker can rely on its variant
fields. When converting a foreign `Dyn` value, seeing `"Ssh"` establishes the
case. A checked conversion must also establish the types of the payload fields
as typed code demands them.

## Public types in auto-discovered files

In a Den-style package, a file can contribute a module and declare the types
used alongside it. The proposal is to declare a discovery root once in
`package.yax`, keep file-local types private, and let a file give an exported
type a qualified public name. For example, `policy/modules/hosts/ssh.yax` could
contain this declaration beside the SSH module.

```yax
pub interface contracts::ssh::SshOptions {
  enabled: Bool,
  port: Int,
}
```

Within `policy`, the import comes from `pkg::contracts::ssh`. A consumer uses
the dependency name from its manifest to import the same type.

```yax
import type { SshOptions } from input::policy::contracts::ssh;
```

The checker indexes explicit public declarations in the dependency’s discovered
source files. Moving the SSH file within that tree preserves the import. If two
files export the same qualified name, the diagnostic points to both. This
extends the existing `mod` proposal without requiring a `mod` declaration for
each auto-imported file. The manifest spelling for discovery is open.
