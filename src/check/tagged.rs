use super::*;

impl Checker<'_> {
    pub(super) fn variant(
        &mut self,
        name: &AttributeKey,
        tag: &AttributeKey,
        fields: &[(Vec<AttributeKey>, Expr)],
        env: &Types,
    ) -> Result<(Type, String)> {
        let Some(concrete) = self
            .aliases
            .get(&name.name)
            .cloned()
            .filter(|t| t.enum_data().is_some())
        else {
            return Err(Error::at(
                name.span.clone(),
                format!("{} is not an enum", name.name),
            ));
        };
        if env.contains_key(&name.name) {
            return Err(Error::at(
                name.span.clone(),
                format!("{} names both an enum and a value", name.name),
            ));
        }
        let ty = concrete.enum_data().unwrap();
        let required = ty.variants.get(&tag.name).ok_or_else(|| {
            Error::at(
                tag.span.clone(),
                format!("unknown variant {}::{}", ty.name, tag.name),
            )
        })?;
        let mut nix = format!("{{ __tag = {}; ", quote(&tag.name));
        let mut supplied = BTreeSet::new();
        for (keys, expr) in fields {
            let key = &keys[0];
            let Some(want) = required.get(&key.name) else {
                return Err(Error::at(
                    key.span.clone(),
                    format!("unknown field {} on {}::{}", key.name, ty.name, tag.name),
                ));
            };
            let value = self.expr_expected(expr, env, Some(want))?;
            expect(want, &value, &expr.span)?;
            let guarded = if satisfies(want, &value.ty) {
                value.nix
            } else {
                guard(&value.nix, want, &self.label(&expr.span, &key.name))
            };
            (self.report_type)(&key.span, want);
            supplied.insert(&key.name);
            nix.push_str(&format!("{} = {guarded}; ", quote(&key.name)));
        }
        if let Some(missing) = required.keys().find(|key| !supplied.contains(key)) {
            return Err(Error::at(
                tag.span.clone(),
                format!("{}::{} requires field {missing}", ty.name, tag.name),
            ));
        }
        nix.push('}');
        let ty = concrete;
        (self.report_type)(&name.span, &ty);
        (self.report_type)(&tag.span, &ty);
        Ok((ty, nix))
    }

    pub(super) fn match_enum(
        &mut self,
        target: &Expr,
        arms: &[MatchArm],
        span: &Span,
        env: &Types,
        expected: Option<&Type>,
    ) -> Result<(Type, String)> {
        let value = self.expr(target, env)?;
        let Some(ty) = value.ty.enum_data() else {
            return Err(Error::at(
                target.span.clone(),
                format!("match requires an enum, found {}", value.ty),
            ));
        };
        let mut seen = BTreeSet::new();
        let mut wildcard = false;
        let mut result = None;
        let mut nix = format!(
            "(let yaxMatch = {}; in builtins.seq yaxMatch.__tag (",
            value.nix
        );
        for arm in arms {
            if wildcard {
                return Err(Error::at(
                    arm.span.clone(),
                    "unreachable arm after wildcard",
                ));
            }
            let mut local = env.clone();
            let mut bindings = String::new();
            if let Some((name, tag)) = &arm.variant {
                if self.aliases.get(&name.name).and_then(Type::enum_data) != Some(ty) {
                    return Err(Error::at(
                        name.span.clone(),
                        format!("expected a variant of {}", ty.name),
                    ));
                }
                let fields = ty.variants.get(&tag.name).ok_or_else(|| {
                    Error::at(
                        tag.span.clone(),
                        format!("unknown variant {}::{}", ty.name, tag.name),
                    )
                })?;
                if !seen.insert(&tag.name) {
                    return Err(Error::at(
                        tag.span.clone(),
                        format!("duplicate match arm {}", tag.name),
                    ));
                }
                for field in &arm.fields {
                    let t = fields.get(&field.name).ok_or_else(|| {
                        Error::at(
                            field.span.clone(),
                            format!("unknown field {} on {}::{}", field.name, ty.name, tag.name),
                        )
                    })?;
                    (self.report_type)(&field.span, t);
                    local.insert(field.name.clone(), t.clone());
                    bindings.push_str(&format!(
                        "yax_{} = yaxMatch.{}; ",
                        field.name,
                        quote(&field.name)
                    ));
                }
                if !arm.open && arm.fields.len() != fields.len() {
                    return Err(Error::at(
                        arm.span.clone(),
                        "bind every payload field or use '..'",
                    ));
                }
                nix.push_str(&format!("if yaxMatch.__tag == {} then ", quote(&tag.name)));
            } else {
                wildcard = true;
            }
            let body = self.expr_expected(&arm.body, &local, expected)?;
            result = Some(match result {
                None => body.ty,
                Some(previous) => join(&previous, &body.ty, &arm.body.span)?,
            });
            if bindings.is_empty() {
                nix.push_str(&body.nix);
            } else {
                nix.push_str(&format!("(let {bindings}in {})", body.nix));
            }
            if !wildcard {
                nix.push_str(" else ");
            }
        }
        let missing = ty
            .variants
            .keys()
            .filter(|name| !seen.contains(name))
            .cloned()
            .collect::<Vec<_>>();
        if !wildcard && !missing.is_empty() {
            return Err(Error::at(
                span.clone(),
                format!(
                    "non-exhaustive match on {}: missing {}",
                    ty.name,
                    missing.join(", ")
                ),
            ));
        }
        if !wildcard {
            nix.push_str(&format!(
                "throw {}",
                quote(&self.label(span, "invalid enum tag"))
            ));
        }
        nix.push_str("))");
        Ok((
            result.expect("an exhaustive match contains at least one arm"),
            nix,
        ))
    }
}
