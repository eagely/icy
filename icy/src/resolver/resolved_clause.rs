use crate::{
    model::{Located, Pat},
    resolver::ResolvedExpr,
};

#[derive(Debug)]
pub struct ResolvedClause {
    pub patterns: Vec<Located<Pat>>,
    pub body: Located<ResolvedExpr>,
}
