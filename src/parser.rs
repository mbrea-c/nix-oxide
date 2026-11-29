use crate::syntax::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Word,
    Number,
    String,
    Path,
    Symbol,
    Comment,
    Eof,
}

#[derive(Clone, Debug)]
pub struct Token<'a> {
    pub kind: Kind,
    pub text: &'a str,
    pub span: Span,
}

pub fn lex(source: &str) -> Result<Vec<Token<'_>>> {
    scan(source).collect()
}

// Failed tokens consume their span so editor clients can continue past a typo.
pub fn scan(source: &str) -> impl Iterator<Item = Result<Token<'_>>> {
    let bytes = source.as_bytes();
    let mut pos = 0;
    std::iter::from_fn(move || {
        while pos < bytes.len() {
            let start = pos;
            let c = bytes[pos];
            let remaining = &source[pos..];
            pos += 1;
            let kind = if c.is_ascii_whitespace() {
                continue;
            } else if c == b'#' {
                while pos < bytes.len() && bytes[pos] != b'\n' {
                    pos += 1
                }
                Kind::Comment
            } else if remaining.starts_with("./") || remaining.starts_with("../") {
                while pos < bytes.len()
                    && (bytes[pos].is_ascii_alphanumeric() || b"._/-+".contains(&bytes[pos]))
                {
                    pos += 1
                }
                let path = &source[start..pos];
                if path.ends_with('/') || path.contains("//") {
                    return Some(Err(Error::at(start..pos, "expected a file path after '/'")));
                }
                Kind::Path
            } else if c.is_ascii_alphabetic() || c == b'_' {
                while pos < bytes.len()
                    && (bytes[pos].is_ascii_alphanumeric() || b"_-'".contains(&bytes[pos]))
                {
                    pos += 1
                }
                Kind::Word
            } else if c.is_ascii_digit()
                || (c == b'-' && bytes.get(pos).is_some_and(u8::is_ascii_digit))
            {
                while pos < bytes.len() && bytes[pos].is_ascii_digit() {
                    pos += 1
                }
                Kind::Number
            } else if c == b'"' {
                let mut closed = false;
                while pos < bytes.len() {
                    match bytes[pos] {
                        b'"' => {
                            pos += 1;
                            closed = true;
                            break;
                        }
                        b'\\' => pos = (pos + 2).min(bytes.len()),
                        _ => pos += 1,
                    }
                }
                if !closed {
                    return Some(Err(Error::at(start..pos, "unterminated string")));
                }
                Kind::String
            } else if remaining.starts_with("=>") {
                pos += 1;
                Kind::Symbol
            } else if b"{}()[]=.:,;<>+".contains(&c) {
                Kind::Symbol
            } else {
                pos = start + remaining.chars().next().unwrap().len_utf8();
                return Some(Err(Error::at(start..pos, "unexpected character")));
            };
            return Some(Ok(Token {
                kind,
                text: &source[start..pos],
                span: start..pos,
            }));
        }
        None
    })
    .chain(std::iter::once(Ok(Token {
        kind: Kind::Eof,
        text: "",
        span: source.len()..source.len(),
    })))
}

pub const KEYWORDS: &[&str] = &[
    "type", "let", "in", "if", "then", "else", "true", "false", "as", "import",
];
pub const BUILTIN_TYPES: &[&str] = &["Bool", "Int", "String", "Path", "List", "Dyn"];

fn decode(t: &Token) -> Result<String> {
    let s: String =
        serde_json::from_str(t.text).map_err(|e| Error::at(t.span.clone(), e.to_string()))?;
    if s.contains('\0') {
        return Err(Error::at(t.span.clone(), "Nix strings cannot contain NUL"));
    }
    Ok(s)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NameRole {
    Type,
    Property,
    Parameter,
    Variable,
    Function,
}

pub fn parse(source: &str) -> Result<File> {
    parse_tokens(lex(source)?, &mut |_, _| {})
}

pub fn parse_tokens(tokens: Vec<Token<'_>>, mark: &mut dyn FnMut(usize, NameRole)) -> Result<File> {
    let tokens = tokens
        .into_iter()
        .filter(|t| t.kind != Kind::Comment)
        .collect();
    let mut p = Parser { tokens, i: 0, mark };
    let mut aliases = BTreeMap::new();
    while p.take("type") {
        let span = p.cur().span.clone();
        let name = p.name(NameRole::Type)?;
        p.expect("=")?;
        let value = p.annotation()?;
        if BUILTIN_TYPES.contains(&name.as_str()) || aliases.insert(name.clone(), value).is_some() {
            return Err(Error::at(span, format!("duplicate type {name}")));
        }
        p.expect(";")?;
    }
    let body = p.expr()?;
    if p.cur().kind != Kind::Eof {
        return Err(p.error("expected end of file"));
    }
    Ok(File { aliases, body })
}

struct Parser<'a, 'm> {
    mark: &'m mut dyn FnMut(usize, NameRole),
    tokens: Vec<Token<'a>>,
    i: usize,
}
impl<'a> Parser<'a, '_> {
    fn cur(&self) -> &Token<'a> {
        &self.tokens[self.i]
    }
    fn bump(&mut self) -> Token<'a> {
        let t = self.cur().clone();
        self.i += 1;
        t
    }
    fn take(&mut self, text: &str) -> bool {
        if self.cur().text == text {
            self.bump();
            true
        } else {
            false
        }
    }
    fn error(&self, msg: &str) -> Error {
        Error::at(self.cur().span.clone(), msg)
    }
    fn expect(&mut self, s: &str) -> Result<()> {
        if self.take(s) {
            Ok(())
        } else {
            Err(self.error(&format!("expected '{s}'")))
        }
    }
    fn name(&mut self, role: NameRole) -> Result<String> {
        if self.cur().kind != Kind::Word || KEYWORDS.contains(&self.cur().text) {
            return Err(self.error("expected an identifier"));
        }
        let t = self.bump();
        (self.mark)(t.span.start, role);
        Ok(t.text.to_owned())
    }
    fn key(&mut self) -> Result<AttributeKey> {
        let span = self.cur().span.clone();
        let key = match self.cur().kind {
            Kind::String => decode(&self.bump())?,
            Kind::Word => self.bump().text.into(),
            _ => return Err(self.error("expected an attribute name")),
        };
        (self.mark)(span.start, NameRole::Property);
        Ok(AttributeKey { name: key, span })
    }
    fn annotation(&mut self) -> Result<Annotation> {
        let start = self.cur().span.start;
        let form = if self.take("{") {
            let mut fields = BTreeMap::new();
            while !self.take("}") {
                let span = self.cur().span.clone();
                let k = self.key()?.name;
                self.expect(":")?;
                if fields.insert(k.clone(), self.annotation()?).is_some() {
                    return Err(Error::at(span, format!("duplicate field {k}")));
                }
                if !self.take(",") {
                    self.expect("}")?;
                    break;
                }
            }
            TypeForm::Record(fields)
        } else if self.cur().text == "List" {
            self.name(NameRole::Type)?;
            self.expect("<")?;
            let t = self.annotation()?;
            self.expect(">")?;
            TypeForm::List(Box::new(t))
        } else {
            TypeForm::Name(self.name(NameRole::Type)?)
        };
        Ok(Annotation {
            span: start..self.tokens[self.i - 1].span.end,
            form,
        })
    }
    fn expr(&mut self) -> Result<Expr> {
        let mut e = self.postfix()?;
        while self.take("+") {
            let r = self.postfix()?;
            e = Expr {
                span: e.span.start..r.span.end,
                form: Form::Add(Box::new(e), Box::new(r)),
            };
        }
        Ok(e)
    }
    fn postfix(&mut self) -> Result<Expr> {
        let mut e = self.atom()?;
        loop {
            let start = e.span.start;
            let form = if self.take(".") {
                Form::Select(Box::new(e), self.key()?)
            } else if self.take("(") {
                loop {
                    let arg = self.expr()?;
                    e = Expr {
                        span: start..arg.span.end,
                        form: Form::Call(Box::new(e), Box::new(arg)),
                    };
                    if !self.take(",") || self.cur().text == ")" {
                        break;
                    }
                }
                self.expect(")")?;
                e.span.end = self.tokens[self.i - 1].span.end;
                continue;
            } else if self.take("as") {
                Form::Cast(Box::new(e), self.annotation()?)
            } else {
                break;
            };
            e = Expr {
                span: start..self.tokens[self.i - 1].span.end,
                form,
            };
        }
        Ok(e)
    }
    fn atom(&mut self) -> Result<Expr> {
        let start = self.cur().span.start;
        let form = if self.take("(") {
            let lambda = self.cur().kind == Kind::Word
                && (self
                    .tokens
                    .get(self.i + 1)
                    .is_some_and(|t| matches!(t.text, ":" | ","))
                    || (self.tokens.get(self.i + 1).is_some_and(|t| t.text == ")")
                        && self.tokens.get(self.i + 2).is_some_and(|t| t.text == "=>")));
            if lambda {
                let mut params = Vec::new();
                let mut names = BTreeSet::new();
                loop {
                    let span = self.cur().span.clone();
                    let param = self.name(NameRole::Parameter)?;
                    if !names.insert(param.clone()) {
                        return Err(Error::at(span, format!("duplicate parameter {param}")));
                    }
                    let ty = if self.take(":") {
                        Some(self.annotation()?)
                    } else {
                        None
                    };
                    params.push((span.start, param, ty));
                    if !self.take(",") || self.cur().text == ")" {
                        break;
                    }
                }
                self.expect(")")?;
                self.expect("=>")?;
                let mut body = self.expr()?;
                for (param_start, param, ty) in params.into_iter().rev() {
                    body = Expr {
                        span: param_start..body.span.end,
                        form: Form::Lambda(param, ty, Box::new(body)),
                    };
                }
                body.form
            } else {
                let e = self.expr()?;
                self.expect(")")?;
                e.form
            }
        } else if self.take("{") {
            let mut fields = Vec::new();
            let mut keys = BTreeSet::<Vec<String>>::new();
            while !self.take("}") {
                let span = self.cur().span.clone();
                let mut key = vec![self.key()?];
                while self.take(".") {
                    key.push(self.key()?);
                }
                let names: Vec<_> = key.iter().map(|k| k.name.clone()).collect();
                // Sorted paths with a common prefix are adjacent.
                let after = keys
                    .range(names.clone()..)
                    .next()
                    .is_some_and(|k| k.starts_with(&names));
                let before = keys
                    .range(..names.clone())
                    .next_back()
                    .is_some_and(|k| names.starts_with(k));
                if before || after {
                    return Err(Error::at(
                        span,
                        format!("conflicting attribute {}", names.join(".")),
                    ));
                }
                keys.insert(names);
                self.expect("=")?;
                fields.push((key, self.expr()?));
                self.expect(";")?;
            }
            Form::Record(fields)
        } else if self.take("[") {
            let mut items = Vec::new();
            while !self.take("]") {
                items.push(self.expr()?);
                if !self.take(",") {
                    self.expect("]")?;
                    break;
                }
            }
            Form::List(items)
        } else if self.take("let") {
            let mut bindings = Vec::new();
            let mut names = BTreeSet::new();
            while !self.take("in") {
                let span = self.cur().span.clone();
                let name = self.name(NameRole::Variable)?;
                if !names.insert(name.clone()) {
                    return Err(Error::at(span, format!("duplicate let binding {name}")));
                }
                self.expect("=")?;
                let value = self.expr()?;
                if matches!(value.form, Form::Lambda(..)) {
                    (self.mark)(span.start, NameRole::Function);
                }
                bindings.push((name, value));
                self.expect(";")?;
            }
            Form::Let(bindings, Box::new(self.expr()?))
        } else if self.take("if") {
            let cond = self.expr()?;
            self.expect("then")?;
            let yes = self.expr()?;
            self.expect("else")?;
            Form::If(Box::new(cond), Box::new(yes), Box::new(self.expr()?))
        } else if self.take("import") {
            if self.cur().kind != Kind::Path {
                return Err(self.error("expected a relative import path"));
            }
            Form::Import(self.bump().text.into())
        } else if self.take("true") {
            Form::Bool(true)
        } else if self.take("false") {
            Form::Bool(false)
        } else {
            match self.cur().kind {
                Kind::Number => {
                    let t = self.bump();
                    Form::Int(
                        t.text
                            .parse()
                            .map_err(|_| Error::at(t.span, "integer out of range"))?,
                    )
                }
                Kind::String => Form::String(decode(&self.bump())?),
                Kind::Path => Form::Path(self.bump().text.into()),
                Kind::Word => Form::Var(self.name(NameRole::Variable)?),
                _ => return Err(self.error("expected an expression")),
            }
        };
        Ok(Expr {
            span: start..self.tokens[self.i - 1].span.end,
            form,
        })
    }
}
