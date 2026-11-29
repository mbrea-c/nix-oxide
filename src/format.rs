use crate::parser::{Kind, NameRole, Token, lex, parse_tokens};
use crate::syntax::Result;
use std::collections::BTreeSet;
use unicode_width::UnicodeWidthStr;

pub fn format(source: &str, max_width: usize) -> Result<String> {
    let mut tokens = lex(source)?;
    let mut single_param_delimiters = BTreeSet::new();
    let mut patterns = BTreeSet::new();
    let mut selectors = BTreeSet::new();
    let mut names = BTreeSet::new();
    let file = parse_tokens(tokens.clone(), &mut |offset, role| {
        if role == NameRole::SingleParamDelimiter {
            single_param_delimiters.insert(offset);
        } else if role == NameRole::PatternDelimiter {
            patterns.insert(offset);
        } else if role == NameRole::MethodOperator {
            selectors.insert(offset);
        } else if matches!(role, NameRole::Property | NameRole::Function) {
            names.insert(offset);
        }
    })?;
    tokens.retain(|t| !single_param_delimiters.contains(&t.span.start));
    let mut after_selector = false;
    let mut out = String::new();
    let mut indent = 0usize;
    let mut newline = false;
    let mut between_items = false;
    let mut prev = "";
    let mut prev_kind = Kind::Eof;
    let mut end = 0;
    let lists = comma_groups(&tokens, &patterns);
    let mut groups = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        if t.kind == Kind::Eof {
            break;
        }
        let s = t.text;
        let inline_comment = t.kind == Kind::Comment
            && !out.is_empty()
            && !source[end..t.span.start].contains('\n')
            && out.rsplit('\n').next().unwrap_or("").width() + 1 + s.trim_end().width()
                <= max_width;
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
        let is_keyword = !names.contains(&t.span.start)
            && !after_selector
            && prev != "."
            && !matches!(next, "=" | "." | ":");
        let pattern_brace = patterns.contains(&t.span.start);
        let closes_group =
            (matches!(s, ")" | "]") || (s == "}" && pattern_brace)) && groups.last() == Some(&true);
        let closes = (s == "}" && !pattern_brace) || closes_group || (s == "in" && is_keyword);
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
            && !after_selector
            && !selectors.contains(&t.span.start)
            && (needs_space(prev, s) || (prev_kind == Kind::Path && s == "."))
        {
            out.push(' ')
        }
        let vertical = lists[i].is_some_and(|flat| {
            let column = out.rsplit('\n').next().unwrap_or("").width();
            flat.saturating_add(column) > max_width
        });
        out.push_str(s);
        newline = false;
        match s {
            "{" if !pattern_brace => {
                groups.push(true);
                indent += 1;
                newline = true
            }
            "(" | "[" | "<" | "{" => {
                groups.push(vertical);
                if vertical {
                    indent += 1;
                    newline = true;
                }
            }
            "}" | ")" | "]" | ">" => {
                groups.pop();
            }
            "let" if is_keyword => {
                indent += 1;
                newline = true
            }
            ";" => {
                newline = true;
            }
            "," if groups.last() == Some(&true) => newline = true,
            _ => {}
        }
        if file.declaration_ends.binary_search(&t.span.end).is_ok() {
            newline = true;
            between_items = true;
        }
        after_selector = selectors.contains(&t.span.start);
        prev = s;
        prev_kind = t.kind;
        end = t.span.end;
    }
    out.push('\n');
    wrap(&out, max_width)
}

// Measure each comma-delimited group once. A comment or a nonempty record
// forces the enclosing list to span lines. Its direct items then share a
// single indentation level, including parameters with nested type annotations.
fn comma_groups(tokens: &[Token<'_>], patterns: &BTreeSet<usize>) -> Vec<Option<usize>> {
    let mut sizes = vec![None; tokens.len()];
    let mut stack = Vec::new();
    let mut width = 0usize;
    let mut hard_breaks = 0usize;
    let mut prev = "";
    for (i, t) in tokens.iter().enumerate() {
        width += usize::from(i > 0 && needs_space(prev, t.text));
        let start = width;
        width += t.text.width();
        match t.text {
            "(" | "[" | "{" | "<" => stack.push((i, start, hard_breaks, false)),
            "," => {
                if let Some((_, _, _, comma)) = stack.last_mut() {
                    *comma = true;
                }
            }
            ")" | "]" | "}" | ">" => {
                if let Some((open, start, breaks, comma)) = stack.pop()
                    && ((comma && matches!(t.text, ")" | "]")) || patterns.contains(&t.span.start))
                {
                    sizes[open] = Some(if breaks == hard_breaks {
                        width - start
                    } else {
                        usize::MAX
                    });
                }
            }
            _ => {}
        }
        if t.kind == Kind::Comment
            || t.text == ";"
            || (prev == "{" && t.text != "}" && !patterns.contains(&tokens[i - 1].span.start))
        {
            hard_breaks += 1;
        }
        prev = t.text;
    }
    sizes
}

// The first pass fixes syntax, comment placement, and hard breaks (records and
// let bindings). Reflow each resulting line at token boundaries. Continuation
// indentation carries into any block opened on the last segment of a line.
fn wrap(source: &str, max_width: usize) -> Result<String> {
    let mut out = String::new();
    let mut levels = vec![0usize];
    for line in source.lines() {
        let code = line.trim_start_matches(' ');
        if code.is_empty() {
            out.push('\n');
            continue;
        }
        let level = (line.len() - code.len()) / 2;
        let closing = code.starts_with('}') || code == "in" || code.starts_with("in ");
        let base = if closing && levels.len() > level + 1 {
            levels[level + 1].saturating_sub(2)
        } else {
            levels[level]
        };
        levels.truncate(level + 1);
        let last_indent = if base.saturating_add(code.width()) <= max_width {
            out.extend(std::iter::repeat_n(' ', base));
            out.push_str(code);
            out.push('\n');
            base
        } else {
            wrap_line(&mut out, code, base, max_width)?
        };
        levels.push(last_indent + 2);
    }
    Ok(out)
}

fn wrap_line(out: &mut String, code: &str, base: usize, width: usize) -> Result<usize> {
    let mut tokens = lex(code)?;
    tokens.pop(); // EOF
    let mut depths = Vec::with_capacity(tokens.len());
    let mut columns = Vec::with_capacity(tokens.len());
    let mut column = 0;
    let mut previous_end = 0;
    let mut depth = 0usize;
    for t in &tokens {
        column += code[previous_end..t.span.start].width();
        let end = column + t.text.width();
        columns.push(column..end);
        column = end;
        previous_end = t.span.end;
        if matches!(t.text, ")" | "]" | ">") {
            depth = depth.saturating_sub(1);
        }
        depths.push(depth);
        if matches!(t.text, "(" | "[" | "<") {
            depth += 1;
        }
    }

    let mut start = 0;
    let mut block_indent = base;
    while start < tokens.len() {
        let first = &tokens[start];
        let extra = if start == 0 || first.kind == Kind::Comment {
            0
        } else {
            2 * depths[start].max(1)
        };
        // Reserve room for the first token even at very narrow widths.
        let indent = (base + extra).min(width.saturating_sub(first.text.width()));
        let available = width - indent;
        let limit = columns[start].start.saturating_add(available);
        let fit = columns
            .partition_point(|span| span.end <= limit)
            .max(start + 1);
        let end = if fit == tokens.len() {
            fit
        } else {
            (start + 1..=fit)
                .min_by_key(|&i| {
                    (
                        break_rank(tokens[i - 1].text, &tokens[i]),
                        depths[i],
                        std::cmp::Reverse(i),
                    )
                })
                .unwrap()
        };
        out.extend(std::iter::repeat_n(' ', indent));
        out.push_str(&code[first.span.start..tokens[end - 1].span.end]);
        out.push('\n');
        if first.kind != Kind::Comment {
            block_indent = indent;
        }
        start = end;
    }
    Ok(block_indent)
}

// Prefer complete lambda heads, arguments and operands. Any two tokens may
// be separated by whitespace when even these logical pieces exceed the limit.
fn break_rank(prev: &str, next: &crate::parser::Token<'_>) -> u8 {
    match (prev, next.text) {
        _ if next.kind == Kind::Comment => 0,
        ("=>", _) => 1,
        (",", _) => 2,
        ("(" | "[", _) => 3,
        ("=" | ":", _) => 4,
        (_, "then" | "else" | "+" | "as") => 5,
        (_, "." | ":" | "::") => 6,
        (_, ";" | "," | ")" | "]" | ">" | "=>" | "(") => 9,
        _ => 8,
    }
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
    if matches!(
        cur,
        "@" | "." | "::" | "," | ";" | ":" | ")" | "]" | ">" | "<"
    ) || matches!(prev, "@" | "." | "::" | "(" | "[" | "<")
    {
        return false;
    }
    if cur == "(" {
        return matches!(
            prev,
            "=" | "=>" | "in" | "let" | "then" | "else" | "if" | "," | "+" | "?"
        );
    }
    true
}
