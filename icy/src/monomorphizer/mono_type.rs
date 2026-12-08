use crate::resolver::SymbolId;
use std::{
    fmt::{Display, Formatter},
    hash::Hash,
};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MonoType {
    Bool,
    Float,
    Int,
    Str,
    Unit,
    Arrow { param: Box<Self>, ret: Box<Self> },
    List { elements: Box<Self> },
    Named(SymbolId, Vec<Self>),
}

impl Display for MonoType {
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
            Self::List { elements } => write!(f, "List<{elements}>"),
            Self::Named(sym, args) => {
                write!(f, "Named#{}", sym.index())?;
                if !args.is_empty() {
                    write!(f, "<")?;
                    for (i, arg) in args.iter().enumerate() {
                        if i > 0 {
                            write!(f, ",")?;
                        }
                        write!(f, "{arg}")?;
                    }
                    write!(f, ">")?;
                }
                Ok(())
            }
        }
    }
}
