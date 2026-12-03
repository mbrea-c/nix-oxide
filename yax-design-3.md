# Yax design notes · 3 December 2026

## Enum methods and structural interfaces

A fleet can publish a structural `Backend` interface today. The agreed design
adds named structs, methods on structs and enums, and explicit `dyn Backend` for
values used through that interface. The first example shows the current
language. The rest of the note describes the design to implement.

### What works today

An interface can require fields and methods, provide default methods, and extend
other interfaces. A record satisfies the interface by supplying the required
members with compatible types. Its author can define extra fields and can supply
the record from a different package.
[Interfaces and methods in Yax at `6dd5770`](https://github.com/mbrea-c/yax/blob/6dd5770/README.md#interfaces-and-methods)

```yax
pub interface Backend {
  name: String,
  endpoint(self): String,
}

let
  staging = {
    name: "staging",
    host: "staging.example.org",
    endpoint(self): String = self.host,
  };
  describe = backend: Backend => {
    name: backend.name,
    address: backend:endpoint(),
  };
in describe(staging)
```

Here `describe` knows the public name and how to obtain an endpoint. The `host`
field is specific to `staging`. Another package could compute the endpoint
differently and pass its record to the same function.

### Attrsets, structs, enums, and interfaces

An **attrset** is an immutable record with fields and, optionally, methods. A
method-bearing literal acts like an anonymous object. A **struct** names a
concrete record type. An **enum** names a concrete type with a closed set of
variants. An **interface** names the fields and methods a consumer requires.
Different concrete types can satisfy the same interface.

| Author's intent                          | Yax form                                                     | Effect                                                                                                     |
| ---------------------------------------- | ------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------- |
| Supply a backend                         | An attrset with the required members                         | Its concrete type satisfies the `Backend` bound and its values can be passed to a `dyn Backend` parameter. |
| Construct a record using shared defaults | `Backend { ... }`                                            | Checks the record and installs the interface's default methods.                                            |
| Name a concrete backend                  | `struct SshBackend { ... }`                                  | Gives every `SshBackend { ... }` construction the same declared type.                                      |
| Define a more specific contract          | `interface ManagedBackend extends Backend { owner: String }` | Every implementation of `ManagedBackend` also satisfies `Backend`.                                         |
| Require two independent contracts        | `Backend & Named`                                            | A value must supply the members of both interfaces.                                                        |
| Implement a contract for a concrete type | `impl Backend for Target { ... }`                            | Checks the requirements for that named struct or enum and supplies method implementations.                 |

**An `impl` block names a concrete receiver type.** Inside
`impl Backend for Target`, `self` has type `Target` and the method can match on
its variants. Inside `impl Backend for SshBackend`, `self` has type `SshBackend`
and the method can use its struct fields.

`ManagedBackend` is a contract. Suppose it independently declares
`name: String`, `endpoint(self): String`, and `owner: String`. A value
satisfying those requirements can be passed to `describe` with its proposed
`dyn Backend` parameter. The first two members suffice, and the extra `owner`
field is allowed. Writing `extends Backend` lets the author inherit the
requirements and defaults.

### Why add named structs?

Each method-bearing attrset literal has a concrete type associated with its site
in the source. If two literals, `direct` and `proxied`, each define their own
`endpoint` method, they have distinct concrete types even when their field and
method signatures match. Calling a factory twice evaluates the same literal site
twice. The resulting values share a concrete type and method implementation
while carrying different data.

A struct lets authors refer to that kind of concrete identity in a public
signature and construct values of the same type at independent source sites.

```yax
pub struct SshBackend {
  name: String,
  host: String,
}

impl Backend for SshBackend {
  endpoint(self): String = self.host,
}
```

A caller can construct `SshBackend { name: "dev", host: "dev.example.org" }` in
one file and a production instance in another. Both fit in `List<SshBackend>`,
whose elements retain access to `host`. A second struct declaration with
identical fields has its own identity. Anonymous attrsets remain useful for
one-off implementations.

### Static dispatch and explicit `dyn`

| Receiver type                                | What the checker knows about `b:endpoint()`                                                                                                                                                      |
| -------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `b: SshBackend` or `b: Target`               | The concrete declaration determines the implementation. A call can go directly to that method. An enum method can still inspect `self.__tag` in the generated Nix to choose a match arm.         |
| A generic parameter `T: Backend` with `b: T` | The bound checks the API and preserves the caller's concrete type. For a concrete `T`, the compiler can select its implementation statically. Returning `T` preserves the caller's type as well. |
| `b: dyn Backend`                             | The caller supplies a value satisfying the interface. Only its interface is visible through `b`. The call is checked against `Backend` and uses the implementation supplied with the value.      |

Use `dyn` whenever an interface is used as a value type, including parameter,
field, return, and list element types. The current example's `backend: Backend`
becomes `backend: dyn Backend`. A `List<dyn Backend>` can contain both an
`SshBackend` and a `Target`. Ordinary calls keep the same `b:endpoint()`
spelling for either dispatch choice.

`dyn Backend` retains a statically checked contract. Existing `Dyn` denotes an
unknown type at a gradual typing boundary. The interface name stays bare in
bounds, `extends` clauses, `impl` declarations, and interface constructors.

### Proposed `impl` blocks

Use `impl Target` for methods owned by the enum. Use `impl Backend for Target`
to have the compiler check a named interface where the implementation is
declared.

```yax
enum Target {
  Local { name: String },
  Ssh { name: String, host: String },
}

impl Backend for Target {
  endpoint(self): String = match self {
    Target::Local { .. } => "localhost",
    Target::Ssh { host, .. } => host,
  },
}
```

With this implementation, `describe(Target::Local { name: "dev" })` would return
`{ name: "dev", address: "localhost" }`. Adding a variant to `Target` makes the
compiler revisit the exhaustive match. A third party can add a new kind of
backend by supplying another value that satisfies `Backend`. Existing matches
over `Target` still cover exactly the variants its author declared.

### Required fields belong to every variant

If an interface author writes `name: String`, callers may read `backend.name`
for **every** backend. At the `impl` declaration, the compiler checks that each
variant supplies a compatible `name` field. Both variants above already do, so
the implementation only defines `endpoint`. The same rule allows `target.name`
on a value statically known to be a `Target`. Access to `host` requires
narrowing to the `Ssh` variant.

Suppose `Local { name: String }` becomes the payload-free variant `Local`. The
diagnostic should identify the implementation, variant, and missing requirement
in one place:

```text
impl Backend for Target: Target::Local is missing field `name` required by Backend
```

The intended API determines the fix.

| What the caller needs                                       | How to express it                                                                                                                           |
| ----------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------- |
| Configuration carried by every target                       | Keep `name: String` and supply the field on every variant. A caller reads `backend.name`.                                                   |
| A label each backend can compute                            | Declare `name(self): String`. A caller uses `backend:name()`. The local variant can return a constant and the SSH variant can use its host. |
| An existing external interface with a required `name` field | Write an explicit `asBackend` adapter that constructs a record with the derived `name` and the required methods.                            |

### Nix representation and package boundaries

Keep the public enum representation as an ordinary Nix attrset, for example
`{ __tag = "Local"; name = "dev"; }`. A direct call on a known `Target` can
compile to a function applied to that value. When a function expects
`dyn Backend`, the compiler can expose the required fields and carry the
implementation with the receiver using Yax’s existing `__methods` convention.
Reading `name` should leave unrelated payload fields unevaluated.

The initial proposal places `impl` blocks in the package that defines the struct
or enum. That gives downstream calls a predictable implementation regardless of
which other packages a consumer imports. The precise Nix encoding at an
interface boundary, including how an unbound method may be reused with another
receiver, is still open.

## Rust type-system features to consider next

| Feature                                                | Direction for Yax                                                                                                                                                                                                                                                     |
| ------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Generic functions and types                            | Prioritize bounded generics. A function accepting a `T` that satisfies `Backend` should be able to return the same `T`, preserving extra fields and the caller’s concrete type. Generic enums would also allow library definitions of `Option<T>` and `Result<T, E>`. |
| `Self` in signatures                                   | Explore this alongside generics. `withPort(self, port: Int): Self` could return an updated value of the caller’s concrete type. Calls through a value typed only as the interface still need a rule.                                                                  |
| Nominal wrappers                                       | Consider distinct types such as `HostName` and `GitRev` that both compile to Nix strings. A type alias alone cannot catch a swap.                                                                                                                                     |
| Associated types and blanket implementations           | Defer until a concrete package API needs them.                                                                                                                                                                                                                        |
| Ownership, borrowing, lifetimes, and mutable receivers | Leave these out. Nix configuration values are immutable, and callers can share a value or return an updated one.                                                                                                                                                      |
