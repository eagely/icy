use crate::model::Located;
use std::fmt::{self, Display, Formatter};

#[derive(Debug, Clone)]
pub enum SourceType {
    Named(Located<String>),
    Unit,
    Var(Located<String>),
}

impl Display for SourceType {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Named(name) | Self::Var(name) => write!(f, "{}", name.node),
            Self::Unit => write!(f, "()"),
        }
    }
}
