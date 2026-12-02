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

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Type {
    Receiver,
    Unit,
    Int,
    Bool,
    String,
    Path,
    Dyn,
    List(Box<Type>),
    Record(BTreeMap<String, Type>),
    Pattern {
        fields: BTreeMap<String, Type>,
        optional: std::collections::BTreeSet<String>,
        open: bool,
    },
    Function(Box<Type>, Box<Type>),
    Enum(EnumType),
}
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EnumType {
    pub id: String,
    pub name: String,
    pub variants: BTreeMap<String, BTreeMap<String, Type>>,
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Enum(ty) => f.write_str(&ty.name),
            Self::Receiver => f.write_str("Self"),
            Self::List(t) => write!(f, "List<{t}>"),
            Self::Function(a, b) => write!(f, "({a}) -> {b}"),
            Self::Pattern {
                fields,
                optional,
                open,
            } => {
                let mut items: Vec<_> = fields
                    .iter()
                    .map(|(name, ty)| {
                        let suffix = if optional.contains(name) { "?" } else { "" };
                        format!("{name}{suffix}: {ty}")
                    })
                    .collect();
                if *open {
                    items.push("...".into());
                }
                write!(f, "{{ {} }}", items.join(", "))
            }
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
    Receiver,
    Name(String),
    Enum(EnumDecl),
    Unit,
    Function(Box<Annotation>, Box<Annotation>),
    Intersection(Vec<Annotation>),
    List(Box<Annotation>),
    Record(BTreeMap<String, Annotation>),
}
#[derive(Clone, Debug)]
pub struct Parameter {
    pub key: AttributeKey,
    pub annotation: Option<Annotation>,
}

#[derive(Clone, Debug)]
pub struct Pattern {
    pub alias: Option<AttributeKey>,
    pub fields: Vec<(Parameter, Option<Expr>)>,
    pub open: bool,
}

#[derive(Clone, Debug)]
pub enum LambdaParam {
    Name(Parameter),
    Pattern(Pattern),
}

#[derive(Clone, Debug)]
pub struct Method {
    pub key: AttributeKey,
    pub receiver: Span,
    pub params: Vec<Parameter>,
    pub result: Option<Annotation>,
    pub body: Option<Expr>,
}

#[derive(Clone, Debug)]
pub struct Interface {
    pub key: AttributeKey,
    pub parents: Vec<AttributeKey>,
    pub fields: Vec<(AttributeKey, Annotation)>,
    pub methods: Vec<Method>,
}

#[derive(Clone, Debug, Default)]
pub struct Record {
    pub constructor: Option<AttributeKey>,
    pub fields: Fields,
    pub methods: Vec<Method>,
}

#[derive(Clone, Debug)]
pub struct EnumDecl {
    pub id: String,
    pub name: String,
    pub variants: BTreeMap<String, BTreeMap<String, Annotation>>,
}

#[derive(Clone, Debug)]
pub struct PublicPath {
    pub segments: Vec<String>,
    pub span: Span,
}

#[derive(Debug)]
pub struct File {
    pub modules: BTreeMap<String, bool>,
    pub public: std::collections::BTreeSet<String>,
    pub public_paths: BTreeMap<String, PublicPath>,
    pub imports: Vec<TypeImport>,
    pub type_only: bool,
    pub interfaces: BTreeMap<String, Interface>,
    pub declaration_ends: Vec<usize>,
    pub aliases: BTreeMap<String, Annotation>,
    pub body: Expr,
}
#[derive(Debug)]
pub struct TypeImport {
    pub names: Vec<AttributeKey>,
    pub path: Vec<String>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub span: Span,
    pub form: Form,
}
#[derive(Clone, Debug)]
pub struct AttributeKey {
    pub name: String,
    pub span: Span,
}

pub type Fields = Vec<(Vec<AttributeKey>, Expr)>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MethodAccess {
    Bound,
    Unbound,
}

#[derive(Clone, Debug)]
pub enum StringPart {
    Text(String),
    Expression(Expr),
}

#[derive(Clone, Debug)]
pub struct MatchArm {
    pub variant: Option<(AttributeKey, AttributeKey)>,
    pub fields: Vec<AttributeKey>,
    pub open: bool,
    pub span: Span,
    pub body: Expr,
}

#[derive(Clone, Debug)]
pub enum Form {
    Unit,
    Int(i64),
    Bool(bool),
    String(String),
    Template {
        indented: bool,
        parts: Vec<StringPart>,
    },
    Path(String),
    Var(String),
    List(Vec<Expr>),
    Record(Record),
    Variant(AttributeKey, AttributeKey, Fields),
    Match(Box<Expr>, Vec<MatchArm>),
    Method(Box<Expr>, AttributeKey, MethodAccess),
    Let(Vec<(String, Expr)>, Box<Expr>),
    Lambda(LambdaParam, Box<Expr>),
    Lookup(String),
    ImportLookup(Box<Expr>),
    Call(Box<Expr>, Box<Expr>),
    Select(Box<Expr>, AttributeKey),
    Cast(Box<Expr>, Annotation),
    Import(String),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    Add(Box<Expr>, Box<Expr>),
}
