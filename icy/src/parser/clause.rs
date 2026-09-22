use crate::{
    model::{Located, Pat},
    parser::Expr,
};

#[derive(Clone, Debug)]
pub struct Clause {
    pub patterns: Vec<Located<Pat>>,
    pub body: Located<Expr>,
}
