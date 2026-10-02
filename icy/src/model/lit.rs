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
            Lit::Bool(b) => b.to_string(),
            Lit::Float(n) => n.to_string(),
            Lit::Int(n) => n.to_string(),
            Lit::Str(s) => format!("\"{}\"", s),
            Lit::Unit => "()".into(),
        };
        write!(f, "{}", s)
    }
}
