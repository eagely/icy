use crate::{
    checker::{TypedClause, TypedExpr},
    model::{Located, Ty},
};

#[derive(Debug)]
pub struct TypedFunction {
    pub name: Located<String>,
    pub clauses: Vec<TypedClause>,
    pub ty: Ty,
}

#[derive(Debug)]
pub enum TypedStmt {
    Expr(TypedExpr),
    Function(TypedFunction),
    Block(Vec<Located<Self>>),
}
