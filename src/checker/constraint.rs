use std::rc::Rc;

use crate::model::{Loc, Located, LocatedExt};

#[derive(Clone)]
pub enum Constraint {
    Addable(usize),
}

impl LocatedExt<Self> for Constraint {
    fn at(self, loc: Rc<Loc>) -> Located<Self> {
        Located { node: self, loc }
    }
}
