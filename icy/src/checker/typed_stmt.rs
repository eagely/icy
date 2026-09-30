use crate::{
    checker::{TypedClause, TypedExpr},
    model::{Located, Ty},
    resolver::SymbolId,
};

#[derive(Debug)]
pub enum TypedStmt {
    Expr(TypedExpr),
    Function(TypedFunction),
    Block(Vec<Located<Self>>),
}

#[derive(Debug)]
pub struct TypedFunction {
    pub sym: SymbolId,
    pub clauses: Vec<TypedClause>,
    pub ty: Ty,
}
