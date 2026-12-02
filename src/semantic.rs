use crate::parser::{self, Kind, NameRole, Token};
use crate::syntax::{Expr, Form, LambdaParam, Method, StringPart};
use std::collections::BTreeMap;

pub const LEGEND: &[&str] = &[
    "keyword",
    "type",
    "parameter",
    "variable",
    "function",
    "property",
    "string",
    "number",
    "comment",
    "operator",
];

type Roles = BTreeMap<usize, NameRole>;

// Name resolution only needs the local syntax tree. Imports and type errors don't
// prevent an editor from highlighting the current buffer.
fn resolve<'a>(expr: &'a Expr, env: &BTreeMap<&'a str, NameRole>, roles: &mut Roles, callee: bool) {
    match &expr.form {
        Form::Var(name) => {
            if let Some((_, role)) = roles.range_mut(expr.span.clone()).next() {
                *role = if callee {
                    NameRole::Function
                } else {
                    env.get(name.as_str())
                        .copied()
                        .unwrap_or(NameRole::Variable)
                };
            }
        }
        Form::Let(bindings, body) => {
            let mut local = env.clone();
            for (name, value) in bindings {
                let role = if matches!(value.form, Form::Lambda(..)) {
                    NameRole::Function
                } else {
                    NameRole::Variable
                };
                local.insert(name, role);
            }
            for (_, value) in bindings {
                resolve(value, &local, roles, false);
            }
            resolve(body, &local, roles, false);
        }
        Form::Lambda(param, body) => {
            let mut local = env.clone();
            match param {
                LambdaParam::Name(p) => {
                    local.insert(&p.key.name, NameRole::Parameter);
                }
                LambdaParam::Pattern(p) => {
                    if let Some(alias) = &p.alias {
                        local.insert(&alias.name, NameRole::Parameter);
                    }
                    for (param, _) in &p.fields {
                        local.insert(&param.key.name, NameRole::Parameter);
                    }
                    for (_, default) in &p.fields {
                        if let Some(value) = default {
                            resolve(value, &local, roles, false);
                        }
                    }
                }
            }
            resolve(body, &local, roles, false);
        }
        Form::Call(f, arg) => {
            resolve(f, env, roles, true);
            resolve(arg, env, roles, false);
        }
        Form::Select(base, key) => {
            resolve(base, env, roles, false);
            if callee {
                roles.insert(key.span.start, NameRole::Function);
            }
        }
        Form::Template { parts, .. } => {
            for part in parts {
                if let StringPart::Expression(e) = part {
                    resolve(e, env, roles, false);
                }
            }
        }
        Form::List(items) => {
            for item in items {
                resolve(item, env, roles, false);
            }
        }
        Form::Method(base, _, _) => resolve(base, env, roles, false),
        Form::Record(record) => {
            for method in &record.methods {
                resolve_method(method, env, roles);
            }
            for (_, value) in &record.fields {
                resolve(value, env, roles, false);
            }
        }
        Form::If(c, a, b) => {
            for value in [c, a, b] {
                resolve(value, env, roles, false);
            }
        }
        Form::Add(a, b) => {
            resolve(a, env, roles, false);
            resolve(b, env, roles, false);
        }
        Form::ImportLookup(value) | Form::Cast(value, _) => resolve(value, env, roles, false),
        Form::Unit
        | Form::Int(_)
        | Form::String(_)
        | Form::Bool(_)
        | Form::Path(_)
        | Form::Lookup(_)
        | Form::Import(_) => {}
    }
}

fn resolve_method<'a>(method: &'a Method, env: &BTreeMap<&'a str, NameRole>, roles: &mut Roles) {
    if let Some(body) = &method.body {
        let mut local = env.clone();
        local.insert("self", NameRole::Parameter);
        for param in &method.params {
            local.insert(&param.key.name, NameRole::Parameter);
        }
        resolve(body, &local, roles, false);
    }
}

fn category(t: &Token, role: Option<&NameRole>, prev: &str) -> Option<&'static str> {
    if let Some(role) = role {
        return Some(match role {
            NameRole::Parameter => "parameter",
            NameRole::Property => "property",
            NameRole::Variable => "variable",
            NameRole::Function => "function",
            NameRole::PatternDelimiter
            | NameRole::OptionalDelimiter
            | NameRole::SingleFieldDelimiter => return None,
            NameRole::MethodOperator => "operator",
            NameRole::Keyword => "keyword",
            NameRole::Type => "type",
        });
    }
    Some(match t.kind {
        Kind::Word | Kind::String if prev == "." => "property",
        Kind::Word if parser::KEYWORDS.contains(&t.text) => "keyword",
        Kind::Word
            if parser::BUILTIN_TYPES.contains(&t.text) || matches!(prev, ":" | "type" | "as") =>
        {
            "type"
        }
        Kind::Word => "variable",
        Kind::String
        | Kind::StringStart
        | Kind::StringEnd
        | Kind::StringContent
        | Kind::Path
        | Kind::Lookup => "string",
        Kind::HoleStart | Kind::HoleEnd => "operator",
        Kind::Number => "number",
        Kind::Comment => "comment",
        Kind::Symbol
            if matches!(
                t.text,
                "=" | "=>" | "->" | "+" | "&" | "::" | "@" | "?" | "..."
            ) =>
        {
            "operator"
        }
        _ => return None,
    })
}

pub fn full(source: &str, augments_syntax: bool) -> Vec<usize> {
    let tokens: Vec<_> = parser::scan(source)
        .map(|item| {
            item.unwrap_or_else(|err| {
                let text = &source[err.span.clone()];
                let kind = if text.starts_with('"') {
                    Kind::String
                } else if text.starts_with("./") || text.starts_with("../") {
                    Kind::Path
                } else {
                    Kind::Symbol
                };
                Token {
                    kind,
                    text,
                    span: err.span,
                }
            })
        })
        .collect();
    let mut roles = Roles::new();
    let file = parser::parse_tokens(tokens.clone(), &mut |start, role| {
        roles.insert(start, role);
    });
    if let Ok(file) = file {
        for interface in file.interfaces.values() {
            for method in &interface.methods {
                resolve_method(method, &BTreeMap::new(), &mut roles);
            }
        }
        resolve(&file.body, &BTreeMap::new(), &mut roles, false);
    }

    let mut data = Vec::new();
    let (mut prev_line, mut prev_start) = (0, 0);
    let mut prev = "";
    let (mut line, mut column, mut end) = (0, 0, 0);
    for t in &tokens {
        let ty = category(t, roles.get(&t.span.start), prev)
            .filter(|name| {
                !(augments_syntax
                    && *name == "string"
                    && matches!(t.kind, Kind::String | Kind::StringContent))
            })
            .and_then(|name| LEGEND.iter().position(|&s| s == name));
        // Report each line separately in UTF-16, including multiline literals.
        for (segment, kind) in [(&source[end..t.span.start], None), (t.text, ty)] {
            for raw in segment.split_inclusive('\n') {
                let length = raw.trim_end_matches(['\r', '\n']).encode_utf16().count();
                if let Some(ty) = kind
                    && length > 0
                {
                    let delta = if line == prev_line {
                        column - prev_start
                    } else {
                        column
                    };
                    data.extend([line - prev_line, delta, length, ty, 0]);
                    (prev_line, prev_start) = (line, column);
                }
                if raw.ends_with('\n') {
                    line += 1;
                    column = 0;
                } else {
                    column += length;
                }
            }
        }
        end = t.span.end;
        if t.kind != Kind::Comment {
            prev = t.text;
        }
    }
    data
}
