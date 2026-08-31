use crate::model::Loc;
use std::{
    fmt::{Display, Formatter},
    rc::Rc,
};

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct Located<T> {
    pub node: T,
    pub loc: Rc<Loc>,
}

pub trait LocatedExt<T> {
    fn at(self, loc: Rc<Loc>) -> Located<T>;
}

impl<T> LocatedExt<Self> for T {
    fn at(self, loc: Rc<Loc>) -> Located<Self> {
        Located { node: self, loc }
    }
}

impl<T: Display> Display for Located<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} at {}", self.node, self.loc)
    }
}

impl<T> Located<T> {
    pub fn map<U, F>(self, f: F) -> Located<U>
    where
        F: FnOnce(T) -> U,
    {
        Located {
            node: f(self.node),
            loc: self.loc,
        }
    }
}
