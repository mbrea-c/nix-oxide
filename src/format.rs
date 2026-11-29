use crate::parser::{Kind, lex, parse};
use crate::syntax::Result;

pub fn format(source: &str) -> Result<String> {
    let body_start = parse(source)?.body.span.start;
    let tokens = lex(source)?;
    let mut out = String::new();
    let mut indent = 0usize;
    let mut newline = false;
    let mut between_items = false;
    let mut prev = "";
    let mut prev_kind = Kind::Eof;
    let mut end = 0;
    let mut groups = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        if t.kind == Kind::Eof {
            break;
        }
        let s = t.text;
        let inline_comment =
            t.kind == Kind::Comment && !out.is_empty() && !source[end..t.span.start].contains('\n');
        if between_items && !inline_comment {
            out.push('\n');
            between_items = false;
        }
        if t.kind == Kind::Comment {
            if inline_comment {
                out.push(' ')
            } else {
                start_line(&mut out, indent)
            }
            out.push_str(s.trim_end());
            newline = true;
            end = t.span.end;
            continue;
        }
        let next = tokens[i + 1..]
            .iter()
            .find(|t| t.kind != Kind::Comment)
            .map(|t| t.text)
            .unwrap_or("");
        let is_keyword = prev != "." && !matches!(next, "=" | "." | ":");
        let closes = s == "}" || (s == "in" && is_keyword);
        if closes {
            indent = indent.saturating_sub(1)
        }
        let empty_braces = prev == "{"
            && s == "}"
            && i.checked_sub(1)
                .is_some_and(|j| tokens[j].kind != Kind::Comment);
        if !empty_braces && (newline || closes) {
            start_line(&mut out, indent)
        } else if !out.is_empty()
            && !empty_braces
            && (needs_space(prev, s) || (prev_kind == Kind::Path && s == "."))
        {
            out.push(' ')
        }
        out.push_str(s);
        newline = false;
        match s {
            "{" => {
                groups.push("{");
                indent += 1;
                newline = true
            }
            "(" | "[" | "<" => groups.push(s),
            "}" | ")" | "]" | ">" => {
                groups.pop();
            }
            "let" if is_keyword => {
                indent += 1;
                newline = true
            }
            ";" => {
                newline = true;
                between_items = t.span.start < body_start;
            }
            "," if groups.last() == Some(&"{") => newline = true,
            _ => {}
        }
        prev = s;
        prev_kind = t.kind;
        end = t.span.end;
    }
    out.push('\n');
    Ok(out)
}
fn start_line(out: &mut String, indent: usize) {
    if !out.is_empty() {
        out.push('\n')
    }
    for _ in 0..indent {
        out.push_str("  ")
    }
}
fn needs_space(prev: &str, cur: &str) -> bool {
    if matches!(cur, "." | "," | ";" | ":" | ")" | "]" | ">" | "<")
        || matches!(prev, "." | "(" | "[" | "<")
    {
        return false;
    }
    if cur == "(" {
        return matches!(
            prev,
            "=" | "=>" | "in" | "let" | "then" | "else" | "if" | "," | "+"
        );
    }
    true
}
