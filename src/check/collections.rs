use super::*;

fn list(item: Type) -> Type {
    Type::List(Box::new(item))
}

struct Builtin {
    receiver: &'static str,
    implementation: &'static str,
}

fn builtin(name: &str) -> Option<Builtin> {
    let (receiver, implementation) = match name {
        "map" => ("isList", "xs: f: builtins.map f xs"),
        "filter" => ("isList", "xs: f: builtins.filter f xs"),
        "any" => ("isList", "xs: f: builtins.any f xs"),
        "all" => ("isList", "xs: f: builtins.all f xs"),
        "length" => ("isList", "xs: _: builtins.length xs"),
        "fold" => (
            "isList",
            "xs: initial: step: builtins.foldl' step initial xs",
        ),
        "keys" => ("isAttrs", "attrs: _: builtins.attrNames attrs"),
        "values" => ("isAttrs", "attrs: _: builtins.attrValues attrs"),
        "mapAttrs" => ("isAttrs", "attrs: f: builtins.mapAttrs f attrs"),
        _ => return None,
    };
    Some(Builtin {
        receiver,
        implementation,
    })
}

// Manifest discovery and code checked as Dyn must dispatch identically.
pub(crate) fn dynamic_method(receiver: &str, name: &str, access: MethodAccess) -> String {
    let attr = quote(name);
    let method = if let Some(b) = builtin(name) {
        format!(
            "if builtins.isAttrs obj && obj ? __methods.{attr} then obj.__methods.{attr} else if builtins.{} obj then ({}) else throw {}",
            b.receiver,
            b.implementation,
            quote(&format!("unknown method {name}"))
        )
    } else {
        format!("obj.__methods.{attr}")
    };
    let applied = if access == MethodAccess::Bound {
        "method obj"
    } else {
        "method"
    };
    format!("(let obj = {receiver}; method = {method}; in {applied})")
}

pub(super) fn select(
    receiver: &Type,
    exact_keys: bool,
    code: &str,
    key: &AttributeKey,
    access: MethodAccess,
) -> Result<Option<(Type, String)>> {
    let name = key.name.as_str();
    let Some(b) = builtin(name) else {
        return Ok(None);
    };
    let result = Type::Param("U#builtin".into());
    let bound = match receiver {
        Type::Dyn => return Ok(Some((Type::Dyn, dynamic_method(code, name, access)))),
        Type::List(t) if b.receiver == "isList" => {
            let predicate = function(*t.clone(), Type::Bool);
            match name {
                "map" => function(function(*t.clone(), result.clone()), list(result)),
                "filter" => function(predicate, receiver.clone()),
                "any" | "all" => function(predicate, Type::Bool),
                "fold" => function(
                    result.clone(),
                    function(
                        function(result.clone(), function(*t.clone(), result.clone())),
                        result,
                    ),
                ),
                "length" => function(Type::Unit, Type::Int),
                _ => unreachable!(),
            }
        }
        Type::Record(fields) if b.receiver == "isAttrs" => {
            if matches!(fields.get("__methods"), Some(Type::Dyn))
                || matches!(fields.get("__methods"),Some(Type::Record(ms)) if ms.contains_key(name))
            {
                return Ok(None);
            }
            let value = fields
                .values()
                .next()
                .filter(|t| {
                    exact_keys && access == MethodAccess::Bound && fields.values().all(|v| v == *t)
                })
                .cloned()
                .unwrap_or(Type::Dyn);
            match name {
                "keys" => function(Type::Unit, list(Type::String)),
                "values" => function(Type::Unit, list(value)),
                "mapAttrs" => function(function(Type::String, function(value, result.clone())), {
                    let mapped = fields.keys().map(|k| (k.clone(), result.clone())).collect();
                    if exact_keys && access == MethodAccess::Bound {
                        Type::Record(mapped)
                    } else {
                        Type::OpenRecord(mapped)
                    }
                }),
                _ => unreachable!(),
            }
        }
        _ => return Ok(None),
    };
    let (sig, nix) = if access == MethodAccess::Bound {
        (bound, format!("(({}) {code})", b.implementation))
    } else {
        (
            function(receiver.clone(), bound),
            format!("({})", b.implementation),
        )
    };
    let sig = if matches!(name, "map" | "fold" | "mapAttrs") {
        generics::poly(&["U#builtin".into()], sig)
    } else {
        sig
    };
    // An open structural view can hide extra values and explicit methods.
    // Dispatch against the actual attrset and enforce the advertised contract.
    let nix = if matches!(receiver, Type::Record(_)) {
        guard(&dynamic_method(code, name, access), &sig, name)
    } else {
        nix
    };
    Ok(Some((sig, nix)))
}
