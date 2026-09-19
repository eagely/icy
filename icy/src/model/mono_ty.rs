use std::{
    fmt::{Display, Formatter},
    hash::Hash,
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MonoTy {
    Bool,
    Float,
    Int,
    Str,
    Unit,
    Arrow { param: Box<Self>, ret: Box<Self> },
    Action { ret: Box<Self> },
    List { elements: Box<Self> },
}

impl Display for MonoTy {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Int => write!(f, "Int"),
            Self::Bool => write!(f, "Bool"),
            Self::Str => write!(f, "Str"),
            Self::Float => write!(f, "Float"),
            Self::Unit => write!(f, "()"),
            Self::Arrow { param, ret } => match param.as_ref() {
                Self::Arrow { .. } => write!(f, "({param}) -> {ret}"),
                _ => write!(f, "{param} -> {ret}"),
            },
            Self::Action { ret } => write!(f, "Action<{ret}>"),
            Self::List { elements } => write!(f, "List<{elements}>"),
        }
    }
}
