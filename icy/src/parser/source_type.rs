use crate::model::Located;
use std::fmt::{self, Display, Formatter};

#[derive(Debug, Clone)]
pub enum SourceType {
    Named(Vec<Located<String>>),
    Unit,
    Var(Located<String>),
    List(Box<Located<Self>>),
    Arrow {
        param: Box<Located<Self>>,
        ret: Box<Located<Self>>,
    },
}

impl SourceType {
    pub fn contains_var(&self) -> bool {
        match self {
            Self::Var(_) => true,
            Self::List(elements) => elements.node.contains_var(),
            Self::Arrow { param, ret } => param.node.contains_var() || ret.node.contains_var(),
            Self::Named(_) | Self::Unit => false,
        }
    }
}

impl Display for SourceType {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Named(path) => {
                for (i, segment) in path.iter().enumerate() {
                    if i > 0 {
                        write!(f, ".")?;
                    }
                    write!(f, "{}", segment.node)?;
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
