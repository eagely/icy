use crate::{
    model::{Located, Type},
    resolver::{ResolvedClause, ResolvedExpr, Signature, SymbolId},
};

#[derive(Clone, Debug)]
pub enum ResolvedStmt {
    Function(ResolvedFunction),
    Expr(ResolvedExpr),
    Impure(Vec<Located<Self>>),
    Enum {
        name: SymbolId,
        items: Vec<SymbolId>,
    },
    Struct {
        name: SymbolId,
        fields: Vec<(SymbolId, Located<Type>)>,
    },
}

#[derive(Clone, Debug)]
pub struct ResolvedFunction {
    pub sym: SymbolId,
    pub declared: Option<Located<Signature>>,
    pub clauses: Vec<ResolvedClause>,
}
