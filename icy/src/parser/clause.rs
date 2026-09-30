use crate::{
    model::Located,
    parser::{UnresolvedExpr, UnresolvedPat},
};

#[derive(Clone, Debug)]
pub struct Clause {
    pub patterns: Vec<Located<UnresolvedPat>>,
    pub body: Located<UnresolvedExpr>,
}
