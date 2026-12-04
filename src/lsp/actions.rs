use super::*;
use crate::parser::{self, Kind};
use crate::syntax::{Fields, Form};

fn requested(params: &Value, kind: &str) -> bool {
    params["context"]["only"].as_array().is_none_or(|only| {
        only.iter().filter_map(Value::as_str).any(|parent| {
            kind == parent
                || kind
                    .strip_prefix(parent)
                    .is_some_and(|tail| tail.starts_with('.'))
        })
    })
}

impl Documents {
    pub(super) fn actions(&self, path: &Path, uri: &str, params: &Value) -> Vec<Value> {
        let Some(source) = self.text.get(path) else {
            return vec![];
        };
        let Some(start) = byte_offset(source, &params["range"]["start"]) else {
            return vec![];
        };
        let Some(end) = byte_offset(source, &params["range"]["end"]) else {
            return vec![];
        };
        let mut actions = Vec::new();
        let mut offer = |title: &str,
                         kind: &str,
                         site: Span,
                         affected: Span,
                         replacement: String| {
            if start > end || start > site.end || end < site.start || !requested(params, kind) {
                return;
            }
            let edit = json!({"range":range(source,&affected),"newText":replacement});
            let changes = if self.versioned_edits {
                json!({"documentChanges":[{"textDocument":{"uri":uri,"version":self.versions[path].1},"edits":[edit]}]})
            } else {
                json!({"changes":{(uri):[edit]}})
            };
            actions.push(json!({"title":title,"kind":kind,"edit":changes}));
        };
        let file = match parser::parse(source) {
            Ok(file) => file,
            Err(error) => {
                if error.message == parser::ATTR_ASSIGNMENT
                    && source.get(error.span.clone()) == Some("=")
                {
                    offer(
                        "Use ':' for the attribute value",
                        "quickfix",
                        error.span.clone(),
                        error.span,
                        ":".into(),
                    );
                }
                return actions;
            }
        };
        if !requested(params, "refactor.rewrite") {
            return actions;
        }
        let index = index::Index::new(&file, source.len());
        for e in index.nodes {
            let fields: &Fields = match &e.form {
                Form::Record(r) => &r.fields,
                Form::Variant(_, _, fields) => fields,
                _ => continue,
            };
            for (keys, value) in fields {
                let first = &keys[0];
                let last = keys.last().unwrap();
                let site = first.span.start..value.span.end;
                if start > site.end || end < site.start {
                    continue;
                }
                let key = &source[first.span.start..last.span.end];
                if keys.len() == 1
                    && matches!(&value.form, Form::Var(n) if n == &first.name)
                    && key == first.name
                {
                    if first.span == value.span {
                        offer(
                            "Expand record shorthand",
                            "refactor.rewrite",
                            site.clone(),
                            site.clone(),
                            format!("{key}: {key}"),
                        );
                    } else if !has_comment(&source[first.span.end..value.span.end]) {
                        offer(
                            "Use record shorthand",
                            "refactor.rewrite",
                            site.clone(),
                            site.clone(),
                            key.to_owned(),
                        );
                    }
                }
                // Enum payloads require simple fields.
                if !matches!(e.form, Form::Record(_)) {
                    continue;
                }
                if keys.len() > 1 {
                    // Replace just the final dot and wrap the value. Preserve comments around the path.
                    let previous = &keys[keys.len() - 2];
                    let between = &source[previous.span.end..last.span.start];
                    if between.trim() == "." {
                        let prefix = &source[first.span.start..previous.span.end];
                        let tail = &source[last.span.start..value.span.end];
                        offer(
                            "Expand dotted attribute",
                            "refactor.rewrite",
                            site.clone(),
                            site.clone(),
                            format!("{prefix}: {{ {tail} }}"),
                        );
                    }
                }
                if let Form::Record(inner) = &value.form
                    && inner.constructor.is_none()
                    && inner.methods.is_empty()
                    && let [(nested, member)] = inner.fields.as_slice()
                    && !has_comment(&source[last.span.end..nested[0].span.start])
                    && !has_comment(&source[member.span.end..value.span.end])
                {
                    let nested_key = &source[nested[0].span.start..nested.last().unwrap().span.end];
                    let pair = if nested[0].span == member.span {
                        format!("{nested_key}: {nested_key}")
                    } else {
                        source[nested[0].span.start..member.span.end].to_owned()
                    };
                    offer(
                        "Flatten nested attribute",
                        "refactor.rewrite",
                        site.clone(),
                        site,
                        format!("{key}.{pair}"),
                    );
                }
            }
        }
        actions
    }
}

fn has_comment(text: &str) -> bool {
    parser::scan(text).any(|t| t.is_err() || t.is_ok_and(|t| t.kind == Kind::Comment))
}
