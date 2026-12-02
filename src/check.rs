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

fn escaped_string(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
        .replace('"', "\\\"")
}

pub fn quote(s: &str) -> String {
    let escaped = escaped_string(s).replace("${", "\\${");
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
pub(crate) type Types = BTreeMap<String, Type>;
mod interfaces;
mod patterns;
mod tagged;
use interfaces::{Defaults, interface_annotation, merge_shapes};

fn resolve(
    a: &Annotation,
    aliases: &Aliases,
    cache: &mut Types,
    visiting: &mut BTreeSet<String>,
) -> Result<Type> {
    Ok(match &a.form {
        TypeForm::Receiver => Type::Receiver,
        TypeForm::Unit => Type::Unit,
        TypeForm::Function(a, b) => Type::Function(
            Box::new(resolve(a, aliases, cache, visiting)?),
            Box::new(resolve(b, aliases, cache, visiting)?),
        ),
        TypeForm::Intersection(parts) => {
            let mut fields = Types::new();
            for part in parts {
                let Type::Record(next) = resolve(part, aliases, cache, visiting)? else {
                    return Err(Error::at(
                        part.span.clone(),
                        "an intersection requires record types",
                    ));
                };
                merge_shapes(&mut fields, next, &part.span)?;
            }
            Type::Record(fields)
        }
        TypeForm::List(t) => Type::List(Box::new(resolve(t, aliases, cache, visiting)?)),
        TypeForm::Record(fields) => Type::Record(
            fields
                .iter()
                .map(|(k, v)| Ok((k.clone(), resolve(v, aliases, cache, visiting)?)))
                .collect::<Result<_>>()?,
        ),
        TypeForm::Enum(decl) => Type::Enum(EnumType {
            id: decl.id.clone(),
            name: decl.name.clone(),
            variants: decl
                .variants
                .iter()
                .map(|(tag, fields)| {
                    let types = fields
                        .iter()
                        .map(|(name, field)| {
                            Ok((name.clone(), resolve(field, aliases, cache, visiting)?))
                        })
                        .collect::<Result<_>>()?;
                    Ok((tag.clone(), types))
                })
                .collect::<Result<_>>()?,
        }),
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
                    return Err(Error::at(
                        a.span.clone(),
                        format!("cyclic type alias or enum {n}"),
                    ));
                }
                let ty = resolve(def, aliases, cache, visiting)?;
                visiting.remove(n);
                cache.insert(n.clone(), ty.clone());
                ty
            }
        },
    })
}

pub(crate) fn accepts(expected: &Type, actual: &Type) -> bool {
    compatible(expected, actual, true)
}

fn compatible(expected: &Type, actual: &Type, check_receivers: bool) -> bool {
    compare(expected, actual, check_receivers, false)
}
pub fn satisfies(expected: &Type, actual: &Type) -> bool {
    compare(expected, actual, true, true)
}
fn compare(expected: &Type, actual: &Type, check_receivers: bool, strict: bool) -> bool {
    let fits = |e: &Type, a: &Type| compare(e, a, check_receivers, strict);
    match (expected, actual) {
        (Type::Dyn | Type::Receiver, _) | (_, Type::Receiver) => true,
        (_, Type::Dyn) => !strict,
        (
            Type::Pattern {
                fields,
                optional,
                open,
            },
            Type::Record(actual),
        ) => patterns::accepts_fields(
            fields,
            optional,
            *open,
            actual,
            &BTreeSet::new(),
            false,
            fits,
        ),
        (
            Type::Pattern {
                fields,
                optional,
                open,
            },
            Type::Pattern {
                fields: actual,
                optional: defaults,
                open: extra,
            },
        ) => patterns::accepts_fields(fields, optional, *open, actual, defaults, *extra, fits),
        (
            Type::Record(required),
            Type::Pattern {
                fields, optional, ..
            },
        ) => required
            .iter()
            .all(|(k, t)| !optional.contains(k) && fields.get(k).is_some_and(|v| fits(t, v))),
        (Type::Record(required), Type::Record(fields)) => required.iter().all(|(name, ty)| {
            let Some(field) = fields.get(name) else {
                return false;
            };
            if !fits(ty, field) {
                return false;
            }
            if check_receivers
                && name == "__methods"
                && let (Type::Record(expected_methods), Type::Record(methods)) = (ty, field)
            {
                // A foreign method must accept its own containing record as self.
                // Its self-relative method slots were already compared above.
                return expected_methods.keys().all(|k| match methods.get(k) {
                    Some(Type::Function(receiver, _)) => compare(receiver, actual, false, strict),
                    _ => true,
                });
            }
            true
        }),
        (Type::List(a), Type::List(b)) => fits(a, b),
        (Type::Function(a, r), Type::Function(b, s)) => fits(b, a) && fits(r, s),
        _ => actual == expected,
    }
}

fn interpolatable(ty: &Type) -> bool {
    match ty {
        Type::String | Type::Path | Type::Dyn => true,
        Type::Record(fields) => match fields.get("__toString") {
            Some(Type::Function(_, ret)) => interpolatable(ret),
            Some(Type::Dyn) => true,
            Some(_) => false,
            None => fields.get("outPath").is_some_and(interpolatable),
        },
        _ => false,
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

fn call_result(fun: &Type, arg: &Type, fun_span: &Span, arg_span: &Span) -> Result<Type> {
    match fun {
        Type::Function(t, r) if accepts(t, arg) => Ok(r.as_ref().clone()),
        Type::Function(t, _) => Err(Error::at(
            arg_span.clone(),
            format!("expected {t}, found {arg}"),
        )),
        Type::Dyn => Ok(Type::Dyn),
        t => Err(Error::at(fun_span.clone(), format!("cannot call {t}"))),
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
        Type::Dyn | Type::Receiver => return value.into(),
        Type::Unit => ("isNull", "v".into()),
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
        Type::Pattern {
            fields, optional, ..
        } => {
            // The native function enforces the argument shape. Guard only supplied
            // optional fields so its defaults still observe their absence.
            let mut out = "v".to_owned();
            for (key, ty) in fields {
                let name = quote(key);
                let checked = guard(&format!("v.{name}"), ty, &format!("{label}.{key}"));
                let update = format!("{{ {name} = {checked}; }}");
                if optional.contains(key) {
                    out.push_str(&format!(" // (if v ? {name} then {update} else {{}})"));
                } else {
                    out.push_str(&format!(" // {update}"));
                }
            }
            ("isAttrs", out)
        }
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
        Type::Enum(ty) => {
            let mut cases = String::new();
            for (tag, fields) in &ty.variants {
                let variant = guard(
                    "v",
                    &Type::Record(fields.clone()),
                    &format!("{label}.{tag}"),
                );
                cases.push_str(&format!("if tag == {} then {variant} else ", quote(tag)));
            }
            let message = quote(&format!("{label}: invalid __tag for {}", ty.name));
            (
                "isAttrs",
                format!("let tag = v.__tag or null; in {cases}throw {message}"),
            )
        }
        Type::Function(arg, result) => {
            let argument = guard("arg", arg, &format!("{label} argument"));
            let body = guard(
                &format!("(v {argument})"),
                result,
                &format!("{label} result"),
            );
            ("isFunction", format!("(arg: {body})"))
        }
    };
    let message = quote(&format!("{label}: expected {ty}"));
    format!("((v: if builtins.{test} v then {body} else throw {message}) {value})")
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Access<'a> {
    Value,
    Field(&'a str),
    Method(&'a str),
}

// Let ordering needs the names; structural receiver inference also needs the
// members read from each name. Both must observe exactly the same scopes.
fn free_variables<'a>(expr: &'a Expr, names: &mut BTreeSet<(&'a str, Access<'a>)>) {
    use Form::*;
    match &expr.form {
        Var(n) => {
            names.insert((n, Access::Value));
        }
        Lookup(_) => {
            names.insert(("__findFile", Access::Value));
            names.insert(("__nixPath", Access::Value));
        }
        ImportLookup(value) => free_variables(value, names),
        Lambda(param, body) => {
            let mut inner = BTreeSet::new();
            free_variables(body, &mut inner);
            match param {
                LambdaParam::Name(p) => inner.retain(|(name, _)| *name != p.key.name),
                LambdaParam::Pattern(pattern) => {
                    for (_, default) in &pattern.fields {
                        if let Some(value) = default {
                            free_variables(value, &mut inner);
                        }
                    }
                    for (p, _) in &pattern.fields {
                        inner.retain(|(name, _)| *name != p.key.name);
                    }
                    if let Some(alias) = &pattern.alias {
                        inner.retain(|(name, _)| *name != alias.name);
                    }
                }
            }
            names.extend(inner);
        }
        Let(bindings, body) => {
            let mut inner = BTreeSet::new();
            for (_, value) in bindings {
                free_variables(value, &mut inner);
            }
            free_variables(body, &mut inner);
            for (name, _) in bindings {
                inner.retain(|(v, _)| *v != name);
            }
            names.extend(inner);
        }
        Call(a, b) | Add(a, b) => {
            free_variables(a, names);
            free_variables(b, names);
        }
        Template { parts, .. } => {
            for part in parts {
                if let StringPart::Expression(e) = part {
                    free_variables(e, names);
                }
            }
        }
        List(items) => {
            for v in items {
                free_variables(v, names)
            }
        }
        Variant(_, _, fields) => {
            for (_, value) in fields {
                free_variables(value, names);
            }
        }
        Match(target, arms) => {
            free_variables(target, names);
            for arm in arms {
                let mut local = BTreeSet::new();
                free_variables(&arm.body, &mut local);
                local.retain(|(name, _)| !arm.fields.iter().any(|field| field.name == *name));
                names.extend(local);
            }
        }
        Record(record) => {
            for (_, v) in &record.fields {
                free_variables(v, names);
            }
            for method in &record.methods {
                let mut local = BTreeSet::new();
                free_variables(method.body.as_ref().unwrap(), &mut local);
                local.retain(|(v, _)| *v != "self");
                for param in &method.params {
                    local.retain(|(v, _)| *v != param.key.name);
                }
                names.extend(local);
            }
        }
        If(c, a, b) => {
            for v in [c, a, b] {
                free_variables(v, names)
            }
        }
        Select(x, key) | Method(x, key, _) if matches!(x.form, Var(_)) => {
            let Var(name) = &x.form else { unreachable!() };
            let access = match &expr.form {
                Select(..) => Access::Field(&key.name),
                _ => Access::Method(&key.name),
            };
            names.insert((name, access));
        }
        Cast(x, _) | Select(x, _) | Method(x, _, _) => free_variables(x, names),
        Unit | Int(_) | Bool(_) | String(_) | Path(_) | Import(_) => {}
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
        let dependencies: BTreeSet<_> = names
            .into_iter()
            .filter_map(|(n, _)| indices.get(n))
            .collect();
        for dep in dependencies {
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

fn definitions(file: &File, path: &Path, context: &crate::modules::Context) -> Aliases {
    let mut definitions = file.aliases.clone();
    for (name, annotation) in &mut definitions {
        if let TypeForm::Enum(decl) = &mut annotation.form {
            decl.id = context.enum_id(path, name);
        }
    }
    definitions
}

pub fn declared_types(
    file: &File,
    path: &Path,
    context: &crate::modules::Context,
    mut imported: Types,
) -> Result<Types> {
    let mut definitions = definitions(file, path, context);
    for (name, interface) in &file.interfaces {
        definitions.insert(name.clone(), interface_annotation(interface));
    }
    for (name, def) in &definitions {
        let ty = resolve(def, &definitions, &mut imported, &mut BTreeSet::new())?;
        imported.insert(name.clone(), ty);
    }
    Ok(imported)
}

// Only the outputs expression runs in the published package. Metadata has
// already been evaluated by the resolver, with Nix's demand semantics.
pub fn retain_outputs(expr: &mut Expr) {
    match &mut expr.form {
        Form::Let(bindings, body) => {
            retain_outputs(body);
            let keep = {
                let mut names = BTreeSet::new();
                free_variables(body, &mut names);
                loop {
                    let size = names.len();
                    for (k, v) in bindings.iter() {
                        if names.iter().any(|(n, _)| n == k) {
                            free_variables(v, &mut names);
                        }
                    }
                    if size == names.len() {
                        break;
                    }
                }
                names
                    .into_iter()
                    .map(|(n, _)| n.to_owned())
                    .collect::<BTreeSet<_>>()
            };
            bindings.retain(|(k, _)| keep.contains(k));
            if bindings.is_empty() {
                *expr = *body.clone();
            }
        }
        Form::Record(r) => r.fields.retain(|(keys, _)| keys[0].name == "outputs"),
        Form::If(_, yes, no) => {
            retain_outputs(yes);
            retain_outputs(no);
        }
        _ => {}
    }
}

fn output_lambda(e: &Expr) -> Option<Span> {
    match &e.form {
        Form::Let(_, body) => output_lambda(body),
        Form::Record(record) => record.fields.iter().find_map(|(keys, value)| {
            if keys.len() == 1
                && keys[0].name == "outputs"
                && let Form::Lambda(_, body) = &value.form
            {
                Some(body.span.clone())
            } else {
                None
            }
        }),
        _ => None,
    }
}

pub type Importer<'a> = dyn FnMut(&str, &Span) -> Result<Value> + 'a;
pub type ReportType<'a> = dyn FnMut(&Span, &Type) + 'a;
pub struct SourceFile<'a> {
    pub syntax: &'a File,
    pub text: &'a str,
    pub path: &'a Path,
}
pub struct Checker<'a> {
    pub file: &'a File,
    pub source: &'a str,
    pub path: &'a Path,
    pub out_dir: &'a Path,
    pub import: &'a mut Importer<'a>,
    definitions: Aliases,
    aliases: Types,
    defaults: Defaults,
    compiled_defaults: BTreeMap<usize, (String, BTreeSet<usize>)>,
    referenced_defaults: BTreeSet<usize>,
    local_defaults: bool,
    default_receivers: BTreeMap<usize, Type>,
    report_type: &'a mut ReportType<'a>,
    outputs_body: Option<Span>,
    outputs_helper: Option<String>,
    output: &'a Path,
    context: &'a crate::modules::Context,
    input_body: Option<Span>,
}

impl<'a> Checker<'a> {
    pub fn run(
        source_file: SourceFile<'a>,
        output: &'a Path,
        report_type: &'a mut ReportType<'a>,
        import: &'a mut Importer<'a>,
        context: &'a crate::modules::Context,
        imported: Types,
    ) -> Result<(Value, Option<String>)> {
        let SourceFile {
            syntax: file,
            text: source,
            path,
        } = source_file;
        let is_flake = path.file_name().is_some_and(|name| name == "flake.yax");
        let outputs_body = if is_flake && let Form::Record(record) = &file.body.form {
            record.fields.iter().find_map(|(keys, expr)| {
                if keys.len() == 1
                    && keys[0].name == "outputs"
                    && let Form::Lambda(LambdaParam::Pattern(_), body) = &expr.form
                {
                    Some(body.span.clone())
                } else {
                    None
                }
            })
        } else {
            None
        };
        let mut definitions = definitions(file, path, context);
        let mut defaults = Defaults::new();
        for (name, ty) in &imported {
            if matches!(ty, Type::Record(_)) {
                defaults.insert(name.clone(), Default::default());
            }
        }
        let mut supersedes = BTreeMap::new();
        for (name, interface) in &file.interfaces {
            interfaces::inherit_defaults(
                name,
                &file.interfaces,
                &mut defaults,
                &mut BTreeSet::new(),
                &mut supersedes,
            )?;
            definitions.insert(name.clone(), interface_annotation(interface));
        }
        let mut c = Self {
            file,
            source,
            path,
            out_dir: output.parent().unwrap(),
            output,
            outputs_body,
            outputs_helper: None,
            import,
            report_type,
            definitions,
            aliases: imported,
            context,
            input_body: if path.file_name().is_some_and(|n| n == "package.yax") {
                output_lambda(&file.body)
            } else {
                None
            },
            defaults,
            compiled_defaults: BTreeMap::new(),
            referenced_defaults: BTreeSet::new(),
            local_defaults: false,
            default_receivers: BTreeMap::new(),
        };
        for (name, def) in &c.definitions {
            let ty = resolve(def, &c.definitions, &mut c.aliases, &mut BTreeSet::new())?;
            c.aliases.insert(name.clone(), ty);
        }
        c.check_defaults()?;
        // Nix requires flake.nix to remain a literal attribute set.
        c.local_defaults = is_flake;
        let mut value = c.expr(&file.body, &Types::new())?;
        value.nix = c.with_defaults(value.nix, &c.referenced_defaults);
        Ok((value, c.outputs_helper))
    }
    fn annotation(&mut self, a: &Annotation) -> Result<Type> {
        resolve(
            a,
            &self.definitions,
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
    fn record_fields(&mut self, fields: &Fields, env: &Types) -> Result<(Types, String)> {
        let mut types = BTreeMap::new();
        let mut out = String::new();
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

        // Every occurrence of a dotted prefix denotes the completed subrecord.
        for (keys, _) in fields {
            let mut branch = &types;
            for key in keys {
                let current = &branch[&key.name];
                (self.report_type)(&key.span, current);
                if let Type::Record(fields) = current {
                    branch = fields;
                }
            }
        }
        Ok((types, out))
    }
    fn expr(&mut self, e: &Expr, env: &Types) -> Result<Value> {
        use Form::*;
        let (ty, nix) = match &e.form {
            Unit => (Type::Unit, "null".into()),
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
            Template { indented, parts } => {
                let delim = if *indented { "''" } else { "\"" };
                let mut code = delim.to_owned();
                for part in parts {
                    match part {
                        StringPart::Text(t) if *indented => code.push_str(t),
                        StringPart::Text(t) => {
                            // Escape dollars even at a fragment boundary, where a
                            // trailing dollar could otherwise swallow the next hole.
                            code.push_str(&escaped_string(t).replace('$', "\\$"));
                        }
                        StringPart::Expression(x) => {
                            let v = self.expr(x, env)?;
                            if !interpolatable(&v.ty) {
                                return Err(Error::at(
                                    x.span.clone(),
                                    format!("cannot interpolate {} into a string", v.ty),
                                ));
                            }
                            code.push_str("${");
                            code.push_str(&v.nix);
                            code.push('}');
                        }
                    }
                }
                code.push_str(delim);
                (Type::String, code)
            }
            Path(p) => (
                Type::Path,
                nix_path(
                    self.out_dir,
                    &crate::modules::source_path(
                        self.path,
                        p,
                        self.context.root.as_deref(),
                        &e.span,
                    )?,
                ),
            ),
            Var(n) => (
                env.get(n)
                    .ok_or_else(|| Error::at(e.span.clone(), format!("unknown variable {n}")))?
                    .clone(),
                format!("yax_{n}"),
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
            Record(record) => self.record(record, env, &e.span)?,
            Variant(name, variant, fields) => self.variant(name, variant, fields, env)?,
            Method(base, key, MethodAccess::Unbound)
                if let Var(name) = &base.form
                    && matches!(self.aliases.get(name), Some(Type::Enum(_))) =>
            {
                self.variant(
                    &AttributeKey {
                        name: name.clone(),
                        span: base.span.clone(),
                    },
                    key,
                    &Vec::new(),
                    env,
                )?
            }
            Method(base, key, unbound) => self.select_method(base, key, *unbound, env)?,
            Match(target, arms) => self.match_enum(target, arms, &e.span, env)?,
            Let(bindings, body) => {
                let mut local = env.clone();
                let mut out = std::string::String::from("(let ");
                for i in binding_order(bindings)? {
                    let (name, value) = &bindings[i];
                    let v = self.expr(value, &local)?;
                    out.push_str(&format!("yax_{name} = {}; ", v.nix));
                    local.insert(name.clone(), v.ty);
                }
                let v = self.expr(body, &local)?;
                (v.ty, format!("{out}in {})", v.nix))
            }
            Lambda(LambdaParam::Pattern(pattern), body) => {
                self.pattern_lambda(pattern, body, env)?
            }
            Lookup(name) => self.lookup(name, env, &e.span)?,
            ImportLookup(path) => {
                let value = self.expr(path, env)?;
                (Type::Dyn, format!("(import {})", value.nix))
            }
            Lambda(LambdaParam::Name(p), body) => {
                let n = &p.key.name;
                let contextual = self.input_body.as_ref() == Some(&body.span);
                let arg = match &p.annotation {
                    Some(a) => self.annotation(a)?,
                    None if contextual => Type::Record(self.context.input_types()),
                    None => Type::Dyn,
                };
                (self.report_type)(&p.key.span, &arg);
                let mut local = env.clone();
                local.insert(n.clone(), arg.clone());
                let v = self.expr(body, &local)?;
                let checked = if contextual && p.annotation.is_none() {
                    "raw".into()
                } else {
                    guard("raw", &arg, &self.label(&e.span, n))
                };
                (
                    Type::Function(Box::new(arg), Box::new(v.ty)),
                    format!("(raw: let yax_{n} = {checked}; in {})", v.nix),
                )
            }
            Call(f, x) => {
                let fun = self.expr(f, env)?;
                let arg = self.expr(x, env)?;
                if self.context.root.is_some()
                    && let Type::Function(expected, _) = &fun.ty
                    && let (Type::Record(required), Type::Record(actual), Form::Record(record)) =
                        (&**expected, &arg.ty, &x.form)
                {
                    for (keys, value) in &record.fields {
                        let key = &keys[0].name;
                        if keys.len() == 1
                            && let (Some(want), Some(got)) = (required.get(key), actual.get(key))
                            && !accepts(want, got)
                        {
                            return Err(Error::at(
                                value.span.clone(),
                                format!("field {key}: expected {want}, found {got}"),
                            ));
                        }
                    }
                }
                let ty = call_result(&fun.ty, &arg.ty, &f.span, &x.span)?;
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
