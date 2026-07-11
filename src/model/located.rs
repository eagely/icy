use std::rc::Rc;

use super::Loc;

#[derive(Clone, Debug, PartialEq, Eq)]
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
