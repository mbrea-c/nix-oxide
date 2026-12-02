use super::*;

type Candidates = BTreeMap<String, BTreeSet<usize>>;
pub(super) type Defaults = BTreeMap<String, Candidates>;

fn annotation(span: &Span, form: TypeForm) -> Annotation {
    Annotation {
        span: span.clone(),
        form,
    }
}

fn dynamic(span: &Span) -> Annotation {
    annotation(span, TypeForm::Name("Dyn".into()))
}

fn arrow(arg: Annotation, result: Annotation) -> Annotation {
    let span = arg.span.clone();
    annotation(&span, TypeForm::Function(Box::new(arg), Box::new(result)))
}

// The receiver slot of an interface signature is self-relative. The selector
// supplies the structural receiver type after the enclosing record is known.
pub(super) fn interface_annotation(interface: &Interface) -> Annotation {
    let span = &interface.key.span;
    let mut fields: BTreeMap<_, _> = interface
        .fields
        .iter()
        .map(|(k, t)| (k.name.clone(), t.clone()))
        .collect();
    let mut table = BTreeMap::new();
    for method in &interface.methods {
        let mut sig = method.result.clone().unwrap();
        if method.params.is_empty() {
            sig = arrow(annotation(span, TypeForm::Unit), sig);
        }
        for p in method.params.iter().rev() {
            sig = arrow(
                p.annotation.clone().unwrap_or_else(|| dynamic(&p.key.span)),
                sig,
            );
        }
        table.insert(
            method.key.name.clone(),
            arrow(annotation(&method.receiver, TypeForm::Receiver), sig),
        );
    }
    if !table.is_empty() {
        fields.insert(
            "__methods".into(),
            annotation(span, TypeForm::Record(table)),
        );
    }
    let mut parts: Vec<_> = interface
        .parents
        .iter()
        .map(|p| annotation(&p.span, TypeForm::Name(p.name.clone())))
        .collect();
    parts.push(annotation(span, TypeForm::Record(fields)));
    annotation(span, TypeForm::Intersection(parts))
}

pub(super) fn merge_shapes(fields: &mut Types, next: Types, span: &Span) -> Result<()> {
    for (name, value) in next {
        if let Some(previous) = fields.get_mut(&name) {
            if let ("__methods", Type::Record(methods), Type::Record(new)) =
                (name.as_str(), &mut *previous, &value)
            {
                for (key, ty) in new {
                    if methods
                        .insert(key.clone(), ty.clone())
                        .is_some_and(|old| old != *ty)
                    {
                        return Err(Error::at(
                            span.clone(),
                            format!("incompatible signatures for method {key}"),
                        ));
                    }
                }
            } else if *previous != value {
                return Err(Error::at(
                    span.clone(),
                    format!("incompatible requirements for field {name}"),
                ));
            }
        } else {
            fields.insert(name, value);
        }
    }
    Ok(())
}

pub(super) fn inherit_defaults(
    name: &str,
    interfaces: &BTreeMap<String, Interface>,
    cache: &mut Defaults,
    active: &mut BTreeSet<String>,
    supersedes: &mut BTreeMap<usize, BTreeSet<usize>>,
) -> Result<()> {
    if cache.contains_key(name) {
        return Ok(());
    }
    let interface = &interfaces[name];
    if !active.insert(name.to_owned()) {
        return Err(Error::at(
            interface.key.span.clone(),
            format!("cyclic interface inheritance at {name}"),
        ));
    }
    let mut methods = Candidates::new();
    for parent in &interface.parents {
        if !interfaces.contains_key(&parent.name) && !cache.contains_key(&parent.name) {
            return Err(Error::at(
                parent.span.clone(),
                format!("unknown parent interface {}", parent.name),
            ));
        }
        inherit_defaults(&parent.name, interfaces, cache, active, supersedes)?;
        for (key, origins) in &cache[&parent.name] {
            methods.entry(key.clone()).or_default().extend(origins);
        }
    }
    // A more specific override also wins when the ancestor comes through
    // another side of a diamond. Unrelated implementations remain ambiguous.
    for candidates in methods.values_mut() {
        let shadowed: BTreeSet<_> = candidates
            .iter()
            .flat_map(|id| &supersedes[id])
            .copied()
            .collect();
        candidates.retain(|id| !shadowed.contains(id));
    }
    for method in &interface.methods {
        let inherited = methods.entry(method.key.name.clone()).or_default();
        if method.body.is_some() {
            let mut replaced = inherited.clone();
            for ancestor in inherited.iter() {
                replaced.extend(&supersedes[ancestor]);
            }
            supersedes.insert(method.key.span.start, replaced);
            *inherited = BTreeSet::from([method.key.span.start]);
        } else {
            inherited.clear();
        }
    }
    active.remove(name);
    cache.insert(name.to_owned(), methods);
    Ok(())
}

fn function(arg: Type, result: Type) -> Type {
    Type::Function(Box::new(arg), Box::new(result))
}

struct Signature {
    params: Vec<Type>,
    result: Type,
}
impl Signature {
    fn bound(&self) -> Type {
        if self.params.is_empty() {
            return function(Type::Unit, self.result.clone());
        }
        self.params
            .iter()
            .rev()
            .fold(self.result.clone(), |result, arg| {
                function(arg.clone(), result)
            })
    }
}

// An anonymous implementation can be reused with any receiver that supplies
// the members it reads. Passing self as a whole value requires its whole shape.
fn inferred_receiver(method: &Method, fields: &Types) -> Type {
    let mut uses = BTreeSet::new();
    free_variables(method.body.as_ref().unwrap(), &mut uses);
    let mut required = Types::new();
    let mut methods = Types::new();
    for (_, access) in uses.into_iter().filter(|(name, _)| *name == "self") {
        match access {
            Access::Value => return Type::Record(fields.clone()),
            Access::Field(name) => {
                if let Some(ty) = fields.get(name) {
                    required.insert(name.to_owned(), ty.clone());
                }
            }
            Access::Method(name) => {
                if let Some(Type::Record(table)) = fields.get("__methods")
                    && let Some(sig) = table.get(name)
                {
                    methods.insert(name.to_owned(), sig.clone());
                }
            }
        }
    }
    if !methods.is_empty() {
        required
            .entry("__methods".into())
            .or_insert(Type::Record(methods));
    }
    Type::Record(required)
}

impl Checker<'_> {
    fn method_signature(&mut self, method: &Method, required: Option<&Type>) -> Result<Signature> {
        let mut expected = required.and_then(|sig| match sig {
            Type::Function(_, bound) => Some(bound.as_ref()),
            _ => None,
        });
        let mut params = Vec::new();
        for p in &method.params {
            let inherited = match expected {
                Some(Type::Function(arg, result)) => {
                    expected = Some(result);
                    Some(arg.as_ref())
                }
                _ => None,
            };
            let ty = match &p.annotation {
                Some(a) => self.annotation(a)?,
                None => inherited.cloned().unwrap_or(Type::Dyn),
            };
            params.push(ty);
        }
        if method.params.is_empty()
            && let Some(Type::Function(unit, result)) = expected
            && **unit == Type::Unit
        {
            expected = Some(result);
        }
        let result = match &method.result {
            Some(a) => self.annotation(a)?,
            None => expected.cloned().unwrap_or(Type::Dyn),
        };
        let sig = Signature { params, result };
        if let Some(Type::Function(_, bound)) = required
            && **bound != sig.bound()
        {
            return Err(Error::at(
                method.key.span.clone(),
                format!("incompatible signature for method {}", method.key.name),
            ));
        }
        Ok(sig)
    }

    fn implementation(
        &mut self,
        method: &Method,
        receiver: &Type,
        sig: &Signature,
        env: &Types,
    ) -> Result<Value> {
        let mut local = env.clone();
        local.insert("self".into(), receiver.clone());
        (self.report_type)(&method.receiver, receiver);
        for (p, ty) in method.params.iter().zip(&sig.params) {
            local.insert(p.key.name.clone(), ty.clone());
            (self.report_type)(&p.key.span, ty);
        }
        let body = method.body.as_ref().unwrap();
        let value = self.expr(body, &local)?;
        expect(&sig.result, &value, &body.span)?;
        let label = self.label(&method.key.span, &method.key.name);
        let mut code = guard(&value.nix, &sig.result, &label);
        let inferred = Signature {
            params: sig.params.clone(),
            result: if sig.result == Type::Dyn && method.result.is_none() {
                value.ty
            } else {
                sig.result.clone()
            },
        };
        if inferred.params.is_empty() {
            code = format!("(_unit: {code})");
        }
        for (p, ty) in method.params.iter().zip(&sig.params).rev() {
            let checked = guard("raw", ty, &self.label(&p.key.span, &p.key.name));
            code = format!("(raw: let yax_{} = {checked}; in {code})", p.key.name);
        }
        let checked = guard("rawSelf", receiver, &format!("{label}.self"));
        let ty = function(receiver.clone(), inferred.bound());
        (self.report_type)(&method.key.span, &ty);
        Ok(Value::new(
            ty,
            format!("(rawSelf: let yax_self = {checked}; in {code})"),
        ))
    }

    pub(super) fn check_defaults(&mut self) -> Result<()> {
        for (name, iface) in &self.file.interfaces {
            for method in &iface.methods {
                self.default_receivers
                    .insert(method.key.span.start, self.aliases[name].clone());
            }
        }
        for (name, iface) in &self.file.interfaces {
            let receiver = self.aliases[name].clone();
            (self.report_type)(&iface.key.span, &receiver);
            let Type::Record(shape) = &receiver else {
                unreachable!()
            };
            for (key, _) in &iface.fields {
                (self.report_type)(&key.span, &shape[&key.name]);
            }
            for parent in &iface.parents {
                (self.report_type)(&parent.span, &self.aliases[&parent.name]);
            }
            for method in &iface.methods {
                let sig = self.method_signature(method, None)?;
                (self.report_type)(&method.receiver, &receiver);
                for (p, ty) in method.params.iter().zip(&sig.params) {
                    (self.report_type)(&p.key.span, ty);
                }
                (self.report_type)(&method.key.span, &function(receiver.clone(), sig.bound()));
                if method.body.is_some() {
                    let value = self.implementation(method, &receiver, &sig, &Types::new())?;
                    self.compiled_defaults.insert(
                        method.key.span.start,
                        (value.nix, std::mem::take(&mut self.referenced_defaults)),
                    );
                }
            }
        }
        Ok(())
    }

    pub(super) fn with_defaults(&self, code: String, roots: &BTreeSet<usize>) -> String {
        if roots.is_empty() {
            return code;
        }
        let mut pending: Vec<_> = roots.iter().copied().collect();
        let mut emitted = BTreeSet::new();
        let mut bindings = String::new();
        while let Some(origin) = pending.pop() {
            if emitted.insert(origin) {
                let (body, dependencies) = &self.compiled_defaults[&origin];
                bindings.push_str(&format!("yaxDefault{origin} = {body}; "));
                pending.extend(dependencies);
            }
        }
        format!("(let {bindings}in {code})")
    }

    pub(super) fn record(
        &mut self,
        record: &Record,
        env: &Types,
        span: &Span,
    ) -> Result<(Type, String)> {
        let (mut fields, mut entries_nix) = self.record_fields(&record.fields, env)?;
        if record.constructor.is_none() && record.methods.is_empty() {
            return Ok((Type::Record(fields), format!("{{ {entries_nix}}}")));
        }
        if fields.contains_key("__methods") {
            return Err(Error::at(
                span.clone(),
                "explicit __methods conflicts with method declarations or interface construction",
            ));
        }
        let mut contract = None;
        let mut defaults = Candidates::new();
        let mut table = Types::new();
        if let Some(key) = &record.constructor {
            defaults = self.defaults.get(&key.name).cloned().ok_or_else(|| {
                Error::at(
                    key.span.clone(),
                    format!("unknown interface constructor {}", key.name),
                )
            })?;
            let shape = self.aliases[&key.name].clone();
            (self.report_type)(&key.span, &shape);
            let Type::Record(attrs) = &shape else {
                unreachable!()
            };
            if let Some(Type::Record(required)) = attrs.get("__methods") {
                table = required.clone();
            }
            contract = Some(shape);
        }
        let mut signatures = Vec::new();
        for method in &record.methods {
            let key = &method.key.name;
            let required = table.get(key);
            let sig = self.method_signature(method, required)?;
            let overrides = required.is_some();
            defaults.remove(key);
            table.insert(key.clone(), function(Type::Receiver, sig.bound()));
            signatures.push((sig, overrides));
        }
        if !table.is_empty() {
            fields.insert("__methods".into(), Type::Record(table.clone()));
        }
        let mut entries = Vec::new();
        let mut used_defaults = BTreeSet::new();
        for (key, origins) in defaults {
            let origin = match origins.len() {
                1 => origins.first().unwrap(),
                0 => {
                    return Err(Error::at(
                        span.clone(),
                        format!("missing required method {key}"),
                    ));
                }
                _ => {
                    return Err(Error::at(
                        span.clone(),
                        format!("conflicting defaults for {key}; provide a method override"),
                    ));
                }
            };
            used_defaults.insert(*origin);
            entries.push(format!("{} = yaxDefault{origin};", quote(&key)));
            // Extracted defaults accept the receiver of their declaring interface,
            // independently of extra fields on this particular constructed value.
            if let Type::Function(_, bound) = &table[&key] {
                table.insert(
                    key.clone(),
                    function(self.default_receivers[origin].clone(), *bound.clone()),
                );
            }
        }
        for (method, (sig, overrides)) in record.methods.iter().zip(signatures) {
            let receiver = if overrides {
                contract.as_ref().unwrap().clone()
            } else {
                inferred_receiver(method, &fields)
            };
            let value = self.implementation(method, &receiver, &sig, env)?;
            entries.push(format!("{} = {};", quote(&method.key.name), value.nix));
            table.insert(method.key.name.clone(), value.ty);
        }
        if !entries.is_empty() {
            fields.insert("__methods".into(), Type::Record(table));
            entries_nix.push_str(&format!("__methods = {{ {} }}; ", entries.join(" ")));
        }
        let mut value = Value::new(Type::Record(fields), format!("{{ {entries_nix}}}"));
        if let Some(shape) = contract {
            expect(&shape, &value, span)?;
            value.nix = guard(
                &value.nix,
                &shape,
                &self.label(span, "interface construction"),
            );
            // Construction establishes the declared types of dynamic fields.
            if let (Type::Record(actual), Type::Record(required)) = (&mut value.ty, shape) {
                for (key, ty) in required {
                    if actual.get(&key) == Some(&Type::Dyn) {
                        actual.insert(key, ty);
                    }
                }
            }
        }
        if self.local_defaults {
            value.nix = self.with_defaults(value.nix, &used_defaults);
        } else {
            self.referenced_defaults.extend(used_defaults);
        }
        Ok((value.ty, value.nix))
    }

    pub(super) fn select_method(
        &mut self,
        base: &Expr,
        key: &AttributeKey,
        access: MethodAccess,
        env: &Types,
    ) -> Result<(Type, String)> {
        let unbound = access == MethodAccess::Unbound;
        let value = self.expr(base, env)?;
        let mut receiver_guard = None;
        let ty = match &value.ty {
            Type::Dyn => Type::Dyn,
            Type::Record(attrs) => {
                let signature = match attrs.get("__methods") {
                    Some(Type::Record(table)) => table.get(&key.name),
                    Some(Type::Dyn) => Some(&Type::Dyn),
                    _ => None,
                }
                .ok_or_else(|| {
                    Error::at(key.span.clone(), format!("unknown method {}", key.name))
                })?;
                match signature {
                    Type::Dyn => Type::Dyn,
                    Type::Function(receiver, result) => {
                        if unbound {
                            if **receiver == Type::Receiver {
                                receiver_guard = Some(guard(
                                    "rawSelf",
                                    &value.ty,
                                    &self.label(&key.span, "unbound self"),
                                ));
                            }
                            function(
                                if **receiver == Type::Receiver {
                                    value.ty.clone()
                                } else {
                                    *receiver.clone()
                                },
                                *result.clone(),
                            )
                        } else {
                            expect(receiver, &value, &base.span)?;
                            *result.clone()
                        }
                    }
                    _ => {
                        return Err(Error::at(
                            key.span.clone(),
                            format!("{} is not a method function", key.name),
                        ));
                    }
                }
            }
            _ => {
                return Err(Error::at(
                    base.span.clone(),
                    format!("cannot select a method on {}", value.ty),
                ));
            }
        };
        (self.report_type)(&key.span, &ty);
        let name = quote(&key.name);
        let code = if unbound {
            let method = format!("({}).__methods.{name}", value.nix);
            if let Some(checked) = receiver_guard {
                format!("(let method = {method}; in rawSelf: method {checked})")
            } else {
                method
            }
        } else {
            format!(
                "(let receiver = {}; in receiver.__methods.{name} receiver)",
                value.nix
            )
        };
        Ok((ty, code))
    }
}
