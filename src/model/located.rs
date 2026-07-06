use std::rc::Rc;

use super::Loc;

#[derive(Clone, Debug)]
pub struct Located<T> {
    pub node: T,
    pub loc: Rc<Loc>,
}

pub trait LocatedExt<T> {
    fn at(self, loc: Rc<Loc>) -> Located<T>;
}
