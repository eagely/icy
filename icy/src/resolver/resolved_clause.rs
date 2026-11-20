use crate::{
    model::{Located, Pat},
    resolver::ResolvedExpr,
};

#[derive(Clone, Debug)]
pub struct ResolvedClause {
    pub patterns: Vec<Located<Pat>>,
    pub body: Located<ResolvedExpr>,
}
