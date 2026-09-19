use crate::model::Loc;
use std::fmt::{Display, Formatter};

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct Located<T> {
    pub node: T,
    pub loc: Loc,
}

pub trait LocatedExt<T> {
    fn at(self, loc: Loc) -> Located<T>;
}

impl<T> LocatedExt<Self> for T {
    fn at(self, loc: Loc) -> Located<Self> {
        Located { node: self, loc }
    }
}

impl<T: Display> Display for Located<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} at {}", self.node, self.loc)
    }
}

impl<T: Copy> Copy for Located<T> {}
