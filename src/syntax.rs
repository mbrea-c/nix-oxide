use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;

pub type Span = Range<usize>;

#[derive(Clone, Debug)]
pub struct Error {
    pub span: Span,
    pub message: String,
}

impl Error {
    pub fn at(span: Span, message: impl Into<String>) -> Self {
        Self {
            span,
            message: message.into(),
        }
    }
}
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Type {
    Int,
    Bool,
    String,
    Path,
    Dyn,
    List(Box<Type>),
    Record(BTreeMap<String, Type>),
    Function(Box<Type>, Box<Type>),
}
impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::List(t) => write!(f, "List<{t}>"),
            Self::Function(a, b) => write!(f, "({a}) -> {b}"),
            Self::Record(fields) => {
                let fields: Vec<_> = fields.iter().map(|(k, v)| format!("{k}: {v}")).collect();
                write!(f, "{{ {} }}", fields.join(", "))
            }
            other => write!(f, "{other:?}"),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Annotation {
    pub span: Span,
    pub form: TypeForm,
}
#[derive(Clone, Debug)]
pub enum TypeForm {
    Name(String),
    List(Box<Annotation>),
    Record(BTreeMap<String, Annotation>),
}
#[derive(Debug)]
pub struct File {
    pub aliases: BTreeMap<String, Annotation>,
    pub body: Expr,
}
#[derive(Debug)]
pub struct Expr {
    pub span: Span,
    pub form: Form,
}
#[derive(Debug)]
pub struct AttributeKey {
    pub name: String,
    pub span: Span,
}

pub type Fields = Vec<(Vec<AttributeKey>, Expr)>;
#[derive(Debug)]
pub enum Form {
    Int(i64),
    Bool(bool),
    String(String),
    Path(String),
    Var(String),
    List(Vec<Expr>),
    Record(Fields),
    Let(Vec<(String, Expr)>, Box<Expr>),
    Lambda(String, Option<Annotation>, Box<Expr>),
    Call(Box<Expr>, Box<Expr>),
    Select(Box<Expr>, AttributeKey),
    Cast(Box<Expr>, Annotation),
    Import(String),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    Add(Box<Expr>, Box<Expr>),
}
