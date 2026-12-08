use crate::model::Located;
use std::fmt::{self, Display, Formatter};

#[derive(Debug, Clone)]
pub enum SourceType {
    Named {
        path: Vec<Located<String>>,
        args: Vec<Located<Self>>,
    },
    Unit,
    Var(Located<String>),
    List(Box<Located<Self>>),
    Arrow {
        param: Box<Located<Self>>,
        ret: Box<Located<Self>>,
    },
}

impl Display for SourceType {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Named { path, args } => {
                for (i, segment) in path.iter().enumerate() {
                    if i > 0 {
                        write!(f, ".")?;
                    }
                    write!(f, "{}", segment.node)?;
                }
                for arg in args {
                    write!(f, " ")?;
                    match &arg.node {
                        Self::Arrow { .. } => write!(f, "({})", arg.node)?,
                        Self::Named { args, .. } if !args.is_empty() => {
                            write!(f, "({})", arg.node)?;
                        }
                        _ => write!(f, "{}", arg.node)?,
                    }
                }
                Ok(())
            }
            Self::Var(name) => write!(f, "{}", name.node),
            Self::Unit => write!(f, "()"),
            Self::List(elements) => write!(f, "[{}]", elements.node),
            Self::Arrow { param, ret } => match param.node {
                Self::Arrow { .. } => write!(f, "({}) -> {}", param.node, ret.node),
                _ => write!(f, "{} -> {}", param.node, ret.node),
            },
        }
    }
}
