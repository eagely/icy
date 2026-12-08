use crate::{
    model::{Located, Type, TypeVar},
    resolver::{ResolvedClause, ResolvedExpr, Signature, SymbolId},
};

#[derive(Clone, Debug)]
pub enum ResolvedStmt {
    Function(ResolvedFunction),
    Expr(ResolvedExpr),
    Impure(Vec<Located<Self>>),
    Enum {
        name: SymbolId,
        params: Vec<TypeVar>,
        items: Vec<SymbolId>,
    },
    Struct {
        name: SymbolId,
        params: Vec<TypeVar>,
        fields: Vec<(SymbolId, Located<Type>)>,
    },
}

#[derive(Clone, Debug)]
pub struct ResolvedFunction {
    pub sym: SymbolId,
    pub declared: Option<Located<Signature>>,
    pub clauses: Vec<ResolvedClause>,
}
