use std::fmt::{Display, Formatter};

#[derive(Clone, Debug, PartialEq)]
pub enum Lit {
    Bool(bool),
    Float(f64),
    Int(i64),
    Str(String),
    Unit,
}

impl Display for Lit {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Self::Bool(b) => b.to_string(),
            Self::Float(n) => n.to_string(),
            Self::Int(n) => n.to_string(),
            Self::Str(s) => format!("\"{s}\""),
            Self::Unit => "()".into(),
        };
        write!(f, "{s}")
    }
}
