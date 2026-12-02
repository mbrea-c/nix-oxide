//! Dependency discovery evaluates only the manifest projection. Do not ask the
//! type checker to resolve imports before we know which packages own them.
use crate::{check::quote, modules, parser, project::Buffers, syntax::*};
use serde::Deserialize;
use std::io::Write;
use std::process::Stdio;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Default, Deserialize)]
pub struct Manifest {
    #[serde(default)]
    pub package: Info,
    #[serde(default)]
    pub inputs: BTreeMap<String, Dependency>,
    #[serde(default)]
    pub export: Export,
}
#[derive(Clone, Default, Deserialize)]
pub struct Info {
    pub name: Option<String>,
    pub version: Option<String>,
}
#[derive(Clone, Default, Deserialize)]
pub struct Export {
    #[serde(default)]
    pub flake: bool,
}
#[derive(Clone, Debug, Default, serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dependency {
    pub kind: Option<String>,
    pub path: Option<String>,
    pub git: Option<String>,
    pub url: Option<String>,
    pub dir: Option<String>,
    pub rev: Option<String>,
    pub branch: Option<String>,
    pub version: Option<String>,
    pub follows: Option<String>,
    #[serde(default)]
    pub shared: bool,
    #[serde(default)]
    pub inputs: BTreeMap<String, Dependency>,
    pub trusted: Option<String>,
    #[serde(rename = "flake")]
    pub is_flake: Option<bool>,
}

pub fn read(path: &Path, buffers: &Buffers) -> Result<Manifest> {
    let source = modules::source(buffers, path)?;
    let file = parser::parse(&source)?;
    let mut stack = BTreeSet::from([path.to_owned()]);
    let value = emit(&file.body, path, buffers, &mut stack, true);
    // Discard Nix string context on serialization and retain local paths as paths
    // in the checkout, rather than copying path-valued descriptors into the store.
    let expr = format!(
        "let m = {value}; paths = x: if builtins.isPath x then toString x else if builtins.isAttrs x then builtins.mapAttrs (_: paths) x else if builtins.isList x then map paths x else x; in paths {{ package=m.package or {{}}; inputs=m.inputs or {{}}; export=m.export or {{}}; }}"
    );
    let mut child = Command::new("nix-instantiate")
        .current_dir(path.parent().unwrap())
        .args(["--eval", "--strict", "--json", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Error::at(0..0, e.to_string()))?;
    let sent = child.stdin.take().unwrap().write_all(expr.as_bytes());
    let out = child
        .wait_with_output()
        .map_err(|e| Error::at(0..0, e.to_string()))?;
    if sent.is_err() && out.status.success() {
        return Err(Error::at(0..0, "could not send manifest to Nix"));
    }
    if !out.status.success() {
        return Err(Error::at(
            file.body.span,
            format!(
                "evaluating package metadata: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ),
        ));
    }
    serde_json::from_slice(&out.stdout)
        .map_err(|e| Error::at(0..0, format!("invalid package metadata: {e}")))
}

fn emit(
    e: &Expr,
    path: &Path,
    buffers: &Buffers,
    stack: &mut BTreeSet<PathBuf>,
    manifest: bool,
) -> String {
    use Form::*;
    let mut sub = |v: &Expr| emit(v, path, buffers, stack, false);
    let fail = |why: &str| format!("(throw {})", quote(&format!("{}: {why}", path.display())));
    match &e.form {
        Unit => "null".into(),
        Int(n) => format!("({n})"),
        Bool(b) => b.to_string(),
        String(s) => quote(s),
        Var(s) => format!("yax_{s}"),
        Path(p) | Import(p) => {
            let target = match modules::source_path(path, p, None, &e.span) {
                Ok(p) => p,
                Err(err) => return fail(&err.message),
            };
            let literal = format!("(/. + {})", quote(&target.to_string_lossy()));
            if matches!(&e.form, Path(_)) {
                return literal;
            }
            if target.extension().is_none_or(|ext| ext != "yax") {
                return format!("(import {literal})");
            }
            if !stack.insert(target.clone()) {
                return fail("cyclic manifest import");
            }
            let result = modules::source(buffers, &target)
                .and_then(|s| parser::parse(&s))
                .map(|f| emit(&f.body, &target, buffers, stack, false))
                .unwrap_or_else(|err| fail(&err.message));
            stack.remove(&target);
            result
        }
        Template { indented, parts } => {
            let delim = if *indented { "''" } else { "\"" };
            let mut s = delim.to_string();
            for p in parts {
                match p {
                    StringPart::Text(t) if *indented => s.push_str(t),
                    StringPart::Text(t) => {
                        let literal = quote(t);
                        s.push_str(&literal[1..literal.len() - 1]);
                    }
                    StringPart::Expression(x) => s.push_str(&format!("${{{}}}", sub(x))),
                }
            }
            s.push_str(delim);
            s
        }
        Record(r) => {
            let mut s = "{ ".to_owned();
            for (keys, v) in &r.fields {
                let key = keys
                    .iter()
                    .map(|k| quote(&k.name))
                    .collect::<Vec<_>>()
                    .join(".");
                if manifest && !matches!(keys[0].name.as_str(), "inputs" | "package" | "export") {
                    continue;
                }
                s.push_str(&format!("{key} = {}; ", sub(v)));
            }
            if !r.methods.is_empty() {
                s.push_str("__methods = { ");
                for m in &r.methods {
                    let mut v = sub(m.body.as_ref().unwrap());
                    if m.params.is_empty() {
                        v = format!("_: {v}");
                    }
                    for p in m.params.iter().rev() {
                        v = format!("yax_{}: {v}", p.key.name);
                    }
                    s.push_str(&format!("{} = yax_self: {v}; ", quote(&m.key.name)));
                }
                s.push_str("}; ");
            }
            s.push('}');
            s
        }
        List(v) => format!(
            "[ {} ]",
            v.iter()
                .map(|x| format!("({})", sub(x)))
                .collect::<Vec<_>>()
                .join(" ")
        ),
        Let(bindings, body) => {
            let vars = bindings
                .iter()
                .map(|(k, v)| format!("yax_{k} = {}; ", sub(v)))
                .collect::<Vec<_>>()
                .join("");
            format!(
                "(let {vars} in {})",
                emit(body, path, buffers, stack, manifest)
            )
        }
        Lambda(LambdaParam::Name(p), body) => format!("(yax_{}: {})", p.key.name, sub(body)),
        Lambda(LambdaParam::Pattern(p), body) => {
            let mut vars = std::string::String::new();
            if let Some(a) = &p.alias {
                vars.push_str(&format!("yax_{}=args; ", a.name));
            }
            for (p, d) in &p.fields {
                let name = &p.key.name;
                let default = d
                    .as_ref()
                    .map(|v| format!(" or {}", sub(v)))
                    .unwrap_or_default();
                vars.push_str(&format!("yax_{name} = args.{}{default}; ", quote(name)));
            }
            let body = sub(body);
            if vars.is_empty() {
                format!("(args: {body})")
            } else {
                format!("(args: let {vars} in {body})")
            }
        }
        Select(v, k) => format!("({}).{}", sub(v), quote(&k.name)),
        Method(v, k, b) => {
            let v = sub(v);
            let method = format!("obj.__methods.{}", quote(&k.name));
            format!(
                "(let obj={v}; in {method}{})",
                if *b == MethodAccess::Bound {
                    " obj"
                } else {
                    ""
                }
            )
        }
        Call(f, x) => format!("(({}) ({}))", sub(f), sub(x)),
        Cast(v, _) => sub(v),
        If(c, a, b) => format!("(if {} then {} else {})", sub(c), sub(a), sub(b)),
        Add(a, b) => format!("({} + {})", sub(a), sub(b)),
        Lookup(s) => format!("<{s}>"),
        ImportLookup(x) => format!("(import {})", sub(x)),
    }
}
