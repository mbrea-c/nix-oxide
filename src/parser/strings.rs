use super::{Kind, Token};
use crate::syntax::{Error, Result};

#[derive(Clone, Copy)]
pub(super) enum Mode {
    Text { indented: bool },
    Hole { braces: usize, string: bool },
}

// Return the byte offset of the next delimiter. Skipping complete escape
// sequences here keeps quotes and interpolation markers inside them literal.
pub(super) fn text_len(s: &str, indented: bool) -> usize {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let rest = &b[i..];
        if rest.starts_with(b"$$") {
            i += 2;
        } else if rest.starts_with(b"${") {
            break;
        } else if indented && rest.starts_with(b"''") {
            match rest.get(2) {
                Some(b'\'' | b'$') => i += 3,
                Some(b'\\') => i += rest.len().min(4),
                _ => break,
            }
        } else if !indented && matches!(b[i], b'"' | b'\n' | b'\r') {
            break;
        } else if !indented && b[i] == b'\\' {
            i += rest.len().min(2);
        } else {
            i += 1;
        }
    }
    i
}

pub(super) fn decode_text(raw: &str, t: &Token) -> Result<String> {
    // JSON already handles Unicode escapes (including surrogate pairs). Yax
    // additionally accepts an escaped dollar sign, as in Nix double quotes.
    let mut json = String::from("\"");
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(escaped) = chars.next() {
                if escaped != '$' {
                    json.push('\\');
                }
                json.push(escaped);
            } else {
                return Err(Error::at(t.span.clone(), "incomplete string escape"));
            }
        } else {
            json.push(c);
        }
    }
    json.push('"');
    let s: String =
        serde_json::from_str(&json).map_err(|e| Error::at(t.span.clone(), e.to_string()))?;
    if s.contains('\0') {
        return Err(Error::at(t.span.clone(), "Nix strings cannot contain NUL"));
    }
    Ok(s)
}

// Formatting treats literal contents, including embedded code, as source text.
pub fn whole_strings<'a>(source: &'a str, tokens: Vec<Token<'a>>) -> Vec<Token<'a>> {
    let mut out = Vec::new();
    let mut depth = 0;
    let mut start = 0;
    for t in tokens {
        if t.kind == Kind::StringStart {
            if depth == 0 {
                start = t.span.start;
            }
            depth += 1;
        } else if depth == 0 {
            out.push(t);
        } else if t.kind == Kind::StringEnd {
            depth -= 1;
            if depth == 0 {
                let span = start..t.span.end;
                out.push(Token {
                    kind: Kind::String,
                    text: &source[span.clone()],
                    span,
                });
            }
        }
    }
    out
}
