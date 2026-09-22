use crate::{
    model::Located,
    monomorphizer::{MonoExpr, MonoTy},
};

#[derive(Debug)]
pub struct MonoFunction {
    pub name: Located<String>,
    pub body: Located<MonoExpr>,
    pub param_types: Vec<MonoTy>,
    pub ret_ty: MonoTy,
}

#[derive(Debug)]
pub enum MonoStmt {
    Expr(MonoExpr),
    Function(MonoFunction),
    Block(Vec<Located<Self>>),
}
