use std::fmt::{Debug, Display, Formatter};

#[derive(Clone, Hash, PartialEq, Eq)]
pub struct Loc {
    pub row: usize,
    pub col: usize,
}

impl Debug for Loc {
    fn fmt(&self, f: &mut Formatter) -> std::fmt::Result {
        write!(f, "{:?}:{:?}", self.row + 1, self.col + 1)
    }
}

impl Display for Loc {
    fn fmt(&self, f: &mut Formatter) -> std::fmt::Result {
        write!(f, "{}:{}", self.row + 1, self.col + 1)
    }
}
