use crate::syntax::*;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub struct Value {
    pub ty: Type,
    pub nix: String,
}
impl Value {
    pub fn new(ty: Type, nix: String) -> Self {
        Self { ty, nix }
    }
}

pub fn quote(s: &str) -> String {
    let escaped = s
        .replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
        .replace('"', "\\\"")
        .replace("${", "\\${");
    format!("\"{escaped}\"")
}

// Nix paths are relative to the emitted file, including when -o relocates it.
pub fn relative(from: &Path, to: &Path) -> String {
    let a: Vec<_> = from.components().collect();
    let b: Vec<_> = to.components().collect();
    let shared = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut path = PathBuf::from(".");
    for _ in shared..a.len() {
        path.push("..")
    }
    for c in &b[shared..] {
        path.push(c.as_os_str())
    }
    path.to_string_lossy().into_owned()
}
pub fn nix_path(dir: &Path, target: &Path) -> String {
    let path = relative(dir, target);
    if path
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"./_+-".contains(&b))
        && path != "."
    {
        path
    } else {
        format!("(./. + {})", quote(&format!("/{}", path)))
    }
}
type Aliases = BTreeMap<String, Annotation>;
type Types = BTreeMap<String, Type>;
fn resolve(
    a: &Annotation,
    aliases: &Aliases,
    cache: &mut Types,
    visiting: &mut BTreeSet<String>,
) -> Result<Type> {
    Ok(match &a.form {
        TypeForm::List(t) => Type::List(Box::new(resolve(t, aliases, cache, visiting)?)),
        TypeForm::Record(fields) => Type::Record(
            fields
                .iter()
                .map(|(k, v)| Ok((k.clone(), resolve(v, aliases, cache, visiting)?)))
                .collect::<Result<_>>()?,
        ),
        TypeForm::Name(n) => match n.as_str() {
            "Int" => Type::Int,
            "Bool" => Type::Bool,
            "String" => Type::String,
            "Path" => Type::Path,
            "Dyn" => Type::Dyn,
            _ => {
                if let Some(t) = cache.get(n) {
                    return Ok(t.clone());
                }
                let def = aliases
                    .get(n)
                    .ok_or_else(|| Error::at(a.span.clone(), format!("unknown type {n}")))?;
                if !visiting.insert(n.clone()) {
                    return Err(Error::at(a.span.clone(), format!("cyclic type alias {n}")));
                }
                let ty = resolve(def, aliases, cache, visiting)?;
                visiting.remove(n);
                cache.insert(n.clone(), ty.clone());
                ty
            }
        },
    })
}

fn accepts(expected: &Type, actual: &Type) -> bool {
    match (expected, actual) {
        (Type::Dyn, _) | (_, Type::Dyn) => true,
        (Type::Record(a), Type::Record(b)) => a
            .iter()
            .all(|(k, v)| b.get(k).is_some_and(|t| accepts(v, t))),
        (Type::List(a), Type::List(b)) => accepts(a, b),
        (Type::Function(a, r), Type::Function(b, s)) => accepts(b, a) && accepts(r, s),
        _ => actual == expected,
    }
}
fn expect(ty: &Type, v: &Value, span: &Span) -> Result<()> {
    if accepts(ty, &v.ty) {
        Ok(())
    } else {
        Err(Error::at(
            span.clone(),
            format!("expected {ty}, found {}", v.ty),
        ))
    }
}

fn join(a: &Type, b: &Type, span: &Span) -> Result<Type> {
    if a == b {
        Ok(a.clone())
    } else if *a == Type::Dyn || *b == Type::Dyn {
        Ok(Type::Dyn)
    } else if let (Type::List(x), Type::List(y)) = (a, b) {
        Ok(Type::List(Box::new(join(x, y, span)?)))
    } else {
        Err(Error::at(
            span.clone(),
            format!("incompatible types {a} and {b}"),
        ))
    }
}

fn guard(value: &str, ty: &Type, label: &str) -> String {
    let (test, body) = match ty {
        Type::Dyn => return value.into(),
        Type::Int => ("isInt", "v".into()),
        Type::Bool => ("isBool", "v".into()),
        Type::String => ("isString", "v".into()),
        Type::Path => ("isPath", "v".into()),
        Type::List(item) => (
            "isList",
            format!(
                "builtins.map (item: {}) v",
                guard("item", item, &format!("{label}[]"))
            ),
        ),
        Type::Record(fields) => {
            let mut out = String::from("v // { ");
            for (k, t) in fields {
                let field = format!("{label}.{k}");
                let missing = quote(&format!("{field}: missing required field"));
                let access = format!("(v.{} or (throw {missing}))", quote(k));
                out.push_str(&format!("{} = {}; ", quote(k), guard(&access, t, &field)));
            }
            out.push('}');
            ("isAttrs", out)
        }
        // Function annotations aren't part of the surface grammar.
        Type::Function(..) => unreachable!("only surface types have boundary contracts"),
    };
    let message = quote(&format!("{label}: expected {ty}"));
    format!("((v: if builtins.{test} v then {body} else throw {message}) {value})")
}

// Nix let bindings share a scope. Infer dependencies first, keeping evaluation lazy.
fn free_variables<'a>(expr: &'a Expr, names: &mut BTreeSet<&'a str>) {
    use Form::*;
    match &expr.form {
        Var(n) => {
            names.insert(n);
        }
        Lambda(n, _, body) => {
            let mut inner = BTreeSet::new();
            free_variables(body, &mut inner);
            inner.remove(n.as_str());
            names.extend(inner);
        }
        Let(bindings, body) => {
            let mut inner = BTreeSet::new();
            for (_, value) in bindings {
                free_variables(value, &mut inner);
            }
            free_variables(body, &mut inner);
            for (name, _) in bindings {
                inner.remove(name.as_str());
            }
            names.extend(inner);
        }
        Call(a, b) | Add(a, b) => {
            free_variables(a, names);
            free_variables(b, names);
        }
        List(items) => {
            for v in items {
                free_variables(v, names)
            }
        }
        Record(fields) => {
            for (_, v) in fields {
                free_variables(v, names)
            }
        }
        If(c, a, b) => {
            for v in [c, a, b] {
                free_variables(v, names)
            }
        }
        Cast(x, _) | Select(x, _) => free_variables(x, names),
        Int(_) | Bool(_) | String(_) | Path(_) | Import(_) => {}
    }
}

fn binding_order(bindings: &[(String, Expr)]) -> Result<Vec<usize>> {
    let indices: BTreeMap<_, _> = bindings
        .iter()
        .enumerate()
        .map(|(i, (n, _))| (n.as_str(), i))
        .collect();
    let mut dependents = vec![Vec::new(); bindings.len()];
    let mut pending = Vec::new();
    let mut ready = std::collections::VecDeque::new();
    for (i, (_, expr)) in bindings.iter().enumerate() {
        let mut names = BTreeSet::new();
        free_variables(expr, &mut names);
        let mut count = 0;
        for dep in names.into_iter().filter_map(|n| indices.get(n)) {
            dependents[*dep].push(i);
            count += 1;
        }
        pending.push(count);
        if count == 0 {
            ready.push_back(i);
        }
    }
    let mut order = Vec::new();
    while let Some(i) = ready.pop_front() {
        order.push(i);
        for &j in &dependents[i] {
            pending[j] -= 1;
            if pending[j] == 0 {
                ready.push_back(j);
            }
        }
    }
    if let Some(i) = pending.iter().position(|count| *count > 0) {
        let (name, expr) = &bindings[i];
        return Err(Error::at(
            expr.span.clone(),
            format!("type of {name} depends on a recursive let binding"),
        ));
    }
    Ok(order)
}

pub type Importer<'a> = dyn FnMut(&str, &Span) -> Result<Value> + 'a;
pub type ReportType<'a> = dyn FnMut(&Span, &Type) + 'a;
pub struct Checker<'a> {
    pub file: &'a File,
    pub source: &'a str,
    pub path: &'a Path,
    pub out_dir: &'a Path,
    pub import: &'a mut Importer<'a>,
    aliases: Types,
    report_type: &'a mut ReportType<'a>,
}

impl<'a> Checker<'a> {
    pub fn run(
        file: &'a File,
        source: &'a str,
        path: &'a Path,
        out_dir: &'a Path,
        report_type: &'a mut ReportType<'a>,
        import: &'a mut Importer<'a>,
    ) -> Result<Value> {
        let mut c = Self {
            file,
            source,
            path,
            out_dir,
            import,
            report_type,
            aliases: Types::new(),
        };
        for def in file.aliases.values() {
            c.annotation(def)?;
        }
        c.expr(&file.body, &Types::new())
    }
    fn annotation(&mut self, a: &Annotation) -> Result<Type> {
        resolve(
            a,
            &self.file.aliases,
            &mut self.aliases,
            &mut BTreeSet::new(),
        )
    }
    fn label(&self, span: &Span, name: &str) -> String {
        let line = self.source[..span.start]
            .bytes()
            .filter(|c| *c == b'\n')
            .count()
            + 1;
        format!(
            "{}:{line}: {name}",
            self.path.file_name().unwrap().to_string_lossy()
        )
    }
    fn expr(&mut self, e: &Expr, env: &Types) -> Result<Value> {
        use Form::*;
        let (ty, nix) = match &e.form {
            Int(n) => (
                Type::Int,
                if *n == i64::MIN {
                    "(-9223372036854775807 - 1)".into()
                } else {
                    format!("({n})")
                },
            ),
            Bool(b) => (Type::Bool, b.to_string()),
            String(s) => (Type::String, quote(s)),
            Path(p) => (
                Type::Path,
                nix_path(self.out_dir, &self.path.parent().unwrap().join(p)),
            ),
            Var(n) => (
                env.get(n)
                    .ok_or_else(|| Error::at(e.span.clone(), format!("unknown variable {n}")))?
                    .clone(),
                format!("ox_{n}"),
            ),
            Import(p) => {
                let v = (self.import)(p, &e.span)?;
                (v.ty, v.nix)
            }
            List(items) => {
                let mut ty = None;
                let mut nix = Vec::new();
                for item in items {
                    let v = self.expr(item, env)?;
                    ty = Some(match ty {
                        None => v.ty,
                        Some(t) => join(&t, &v.ty, &item.span)?,
                    });
                    nix.push(format!("({})", v.nix));
                }
                (
                    Type::List(Box::new(ty.unwrap_or(Type::Dyn))),
                    format!("[ {} ]", nix.join(" ")),
                )
            }
            Record(fields) => {
                let mut types = BTreeMap::new();
                let mut out = std::string::String::from("{ ");
                for (keys, expr) in fields {
                    let v = self.expr(expr, env)?;
                    let mut branch = &mut types;
                    for k in &keys[..keys.len() - 1] {
                        let t = branch
                            .entry(k.name.clone())
                            .or_insert_with(|| Type::Record(BTreeMap::new()));
                        let Type::Record(b) = t else {
                            unreachable!("parser rejected overlapping fields")
                        };
                        branch = b;
                    }
                    branch.insert(keys.last().unwrap().name.clone(), v.ty);
                    let attr = keys
                        .iter()
                        .map(|k| quote(&k.name))
                        .collect::<Vec<_>>()
                        .join(".");
                    out.push_str(&format!("{attr} = {}; ", v.nix));
                }
                out.push('}');
                let ty = Type::Record(types);
                // Every occurrence of a dotted prefix denotes the completed subrecord.
                for (keys, _) in fields {
                    let mut current = &ty;
                    for key in keys {
                        let Type::Record(children) = current else {
                            unreachable!("validated attribute path")
                        };
                        current = &children[&key.name];
                        (self.report_type)(&key.span, current);
                    }
                }
                (ty, out)
            }
            Let(bindings, body) => {
                let mut local = env.clone();
                let mut out = std::string::String::from("(let ");
                for i in binding_order(bindings)? {
                    let (name, value) = &bindings[i];
                    let v = self.expr(value, &local)?;
                    out.push_str(&format!("ox_{name} = {}; ", v.nix));
                    local.insert(name.clone(), v.ty);
                }
                let v = self.expr(body, &local)?;
                (v.ty, format!("{out}in {})", v.nix))
            }
            Lambda(n, a, body) => {
                let arg = match a {
                    Some(a) => self.annotation(a)?,
                    None => Type::Dyn,
                };
                let mut local = env.clone();
                local.insert(n.clone(), arg.clone());
                let v = self.expr(body, &local)?;
                let checked = guard("raw", &arg, &self.label(&e.span, n));
                (
                    Type::Function(Box::new(arg), Box::new(v.ty)),
                    format!("(raw: let ox_{n} = {checked}; in {})", v.nix),
                )
            }
            Call(f, x) => {
                let fun = self.expr(f, env)?;
                let arg = self.expr(x, env)?;
                let ty = match &fun.ty {
                    Type::Function(t, r) => {
                        expect(t, &arg, &x.span)?;
                        r.as_ref().clone()
                    }
                    Type::Dyn => Type::Dyn,
                    t => return Err(Error::at(f.span.clone(), format!("cannot call {t}"))),
                };
                (ty, format!("({} {})", fun.nix, arg.nix))
            }
            Select(base, key) => {
                let k = &key.name;
                let v = self.expr(base, env)?;
                let ty = match &v.ty {
                    Type::Dyn => Type::Dyn,
                    Type::Record(fields) => fields
                        .get(k)
                        .ok_or_else(|| Error::at(e.span.clone(), format!("unknown field {k}")))?
                        .clone(),
                    t => {
                        return Err(Error::at(
                            e.span.clone(),
                            format!("cannot select {k} on {t}"),
                        ));
                    }
                };
                (self.report_type)(&key.span, &ty);
                (ty, format!("({}).{}", v.nix, quote(k)))
            }
            Cast(x, a) => {
                let v = self.expr(x, env)?;
                let ty = self.annotation(a)?;
                expect(&ty, &v, &x.span)?;
                let code = guard(&v.nix, &ty, &self.label(&e.span, "cast"));
                (ty, code)
            }
            If(c, a, b) => {
                let cond = self.expr(c, env)?;
                expect(&Type::Bool, &cond, &c.span)?;
                let yes = self.expr(a, env)?;
                let no = self.expr(b, env)?;
                (
                    join(&yes.ty, &no.ty, &b.span)?,
                    format!("(if {} then {} else {})", cond.nix, yes.nix, no.nix),
                )
            }
            Add(a, b) => {
                let mut operands = Vec::new();
                for x in [a, b] {
                    let v = self.expr(x, env)?;
                    expect(&Type::Int, &v, &x.span)?;
                    operands.push(if v.ty == Type::Dyn {
                        guard(&v.nix, &Type::Int, &self.label(&x.span, "addition"))
                    } else {
                        v.nix
                    });
                }
                (Type::Int, format!("({} + {})", operands[0], operands[1]))
            }
        };
        (self.report_type)(&e.span, &ty);
        Ok(Value::new(ty, nix))
    }
}
