use crate::model::{Expr, Located, Pat};

#[derive(Clone, Debug)]
pub struct Clause {
    pub patterns: Vec<Located<Pat>>,
    pub body: Located<Expr>,
}
