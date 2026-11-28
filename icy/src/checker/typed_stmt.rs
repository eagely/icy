use crate::{
    checker::{TypedClause, TypedExpr},
    model::{Located, Type},
    resolver::SymbolId,
};

#[derive(Clone, Debug)]
pub enum TypedStmt {
    Expr(TypedExpr),
    Function(TypedFunction),
    Block(Vec<Located<Self>>),
}

#[derive(Clone, Debug)]
pub struct TypedFunction {
    pub sym: SymbolId,
    pub clauses: Vec<TypedClause>,
    pub ty: Type,
}
