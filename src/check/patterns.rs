use super::*;

// An argument can omit only defaulted fields. Closed patterns also reject extras.
pub(super) fn accepts_fields(
    fields: &Types,
    optional: &BTreeSet<String>,
    open: bool,
    actual: &Types,
    defaults: &BTreeSet<String>,
    extra: bool,
    fits: impl Fn(&Type, &Type) -> bool,
) -> bool {
    (open || (!extra && actual.keys().all(|k| fields.contains_key(k))))
        && fields.iter().all(|(k, ty)| {
            (optional.contains(k) || (actual.contains_key(k) && !defaults.contains(k)))
                && actual.get(k).is_none_or(|a| fits(ty, a))
        })
}

impl Checker<'_> {
    pub(super) fn pattern_lambda(
        &mut self,
        pattern: &Pattern,
        body: &Expr,
        env: &Types,
    ) -> Result<(Type, String)> {
        let mut fields = Types::new();
        let mut optional = BTreeSet::new();
        let mut local = env.clone();
        let mut formals = Vec::new();
        for (param, default) in &pattern.fields {
            let name = &param.key.name;
            let ty = match &param.annotation {
                Some(a) => self.annotation(a)?,
                None => Type::Dyn,
            };
            (self.report_type)(&param.key.span, &ty);
            local.insert(name.clone(), ty.clone());
            fields.insert(name.clone(), ty);
            if default.is_some() {
                optional.insert(name.clone());
                formals.push(format!("{name} ? null"));
            } else {
                formals.push(name.clone());
            }
        }
        if pattern.open {
            formals.push("...".into());
        }

        let fresh = |base: &str| {
            let mut name = base.to_owned();
            while fields.contains_key(&name) {
                name.push('\'');
            }
            name
        };
        let whole = fresh("oxArgs");
        let mut bindings = String::new();
        if let Some(alias) = &pattern.alias {
            // The whole argument contains only what the caller supplied.
            let ty = if pattern.open || !optional.is_empty() {
                Type::Dyn
            } else {
                Type::Record(fields.clone())
            };
            (self.report_type)(&alias.span, &ty);
            local.insert(alias.name.clone(), ty);
            bindings.push_str(&format!("ox_{} = {whole}; ", alias.name));
        }
        for (param, default) in &pattern.fields {
            let key = &param.key;
            let mut access = format!("{whole}.{}", quote(&key.name));
            if let Some(default) = default {
                let value = self.expr(default, &local)?;
                expect(&fields[&key.name], &value, &default.span)?;
                access = format!("({access} or {})", value.nix);
            }
            let checked = guard(
                &access,
                &fields[&key.name],
                &self.label(&key.span, &key.name),
            );
            bindings.push_str(&format!("ox_{} = {checked}; ", key.name));
        }
        let result = self.expr(body, &local)?;
        let inner = if bindings.is_empty() {
            result.nix
        } else {
            format!("let {bindings}in {}", result.nix)
        };
        // Keep source-level Nix formals out of the scope of all compiled Ox code,
        // including references to outer variables, builtins and sibling defaults.
        let head = format!("{whole}@{{ {} }}", formals.join(", "));
        let captures = fields.keys().any(|name| {
            matches!(name.as_str(), "builtins" | "throw" | "null")
                || name
                    .strip_prefix("ox_")
                    .is_some_and(|outer| env.contains_key(outer))
                || name.starts_with("oxDefault")
                || (self.local_defaults
                    && !self.defaults.is_empty()
                    && matches!(name.as_str(), "__findFile" | "__nixPath"))
        });
        let nix = if !captures {
            format!("({head}: {inner})")
        } else if self.outputs_body.as_ref() == Some(&body.span) {
            // Flake readers require the outputs value itself to be a literal
            // lambda. An imported body also keeps its builtins in lexical scope.
            let path = nix_path(self.out_dir, &self.output.with_extension("ox-outputs.nix"));
            self.outputs_helper = Some(format!("{whole}: {inner}"));
            format!("({head}: (import {path}) {whole})")
        } else {
            let helper = fresh("oxBody");
            format!("(let {helper} = {whole}: {inner}; in {head}: {helper} {whole})")
        };
        let domain = Type::Pattern {
            fields,
            optional,
            open: pattern.open,
        };
        Ok((Type::Function(Box::new(domain), Box::new(result.ty)), nix))
    }

    pub(super) fn lookup(&self, name: &str, env: &Types, span: &Span) -> Result<(Type, String)> {
        let resolver = env.get("__findFile");
        let path = env.get("__nixPath");
        if resolver.is_none() && path.is_none() {
            return Ok((Type::Path, format!("<{name}>")));
        }
        let ty = if let Some(fun) = resolver {
            let next = call_result(fun, path.unwrap_or(&Type::Dyn), span, span)?;
            call_result(&next, &Type::String, span, span)?
        } else {
            Type::Path
        };
        let find = if resolver.is_some() {
            "ox___findFile"
        } else {
            "__findFile"
        };
        let path = if path.is_some() {
            "ox___nixPath"
        } else {
            "__nixPath"
        };
        Ok((ty, format!("({find} {path} {})", quote(name))))
    }
}
