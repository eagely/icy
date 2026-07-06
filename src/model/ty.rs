use std::fmt::{Display, Formatter};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ty {
    Int,
    Bool,
    Str,
    Float,
    Unit,
    Arrow { param: Box<Self>, ret: Box<Self> },
    Action { ret: Box<Self> },
    Var(usize),
}

impl Display for Ty {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Int => write!(f, "Int"),
            Self::Bool => write!(f, "Bool"),
            Self::Str => write!(f, "Str"),
            Self::Float => write!(f, "Float"),
            Self::Unit => write!(f, "()"),
            Self::Var(id) => write!(f, "'t{id}"),
            Self::Arrow { param, ret } => match param.as_ref() {
                Self::Arrow { .. } => write!(f, "({param}) -> {ret}"),
                _ => write!(f, "{param} -> {ret}"),
            },
            Self::Action { ret } => write!(f, "Action<{ret}>"),
        }
    }
}
