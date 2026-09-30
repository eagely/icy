use crate::{
    model::Located,
    resolver::{ResolvedClause, ResolvedExpr, Signature, SymbolId},
};

#[derive(Debug)]
pub enum ResolvedStmt {
    Function(ResolvedFunction),
    Expr(ResolvedExpr),
    Impure(Vec<Located<Self>>),
}

#[derive(Debug)]
pub struct ResolvedFunction {
    pub sym: SymbolId,
    pub declared: Option<Located<Signature>>,
    pub clauses: Vec<ResolvedClause>,
}
