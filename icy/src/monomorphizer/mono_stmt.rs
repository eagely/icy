use crate::{
    model::Located,
    monomorphizer::{MonoExpr, concrete_signature::ConcreteSignature},
    resolver::SymbolId,
};

#[derive(Debug)]
pub enum MonoStmt {
    Expr(MonoExpr),
    Function(MonoFunction),
    Block(Vec<Located<Self>>),
}

#[derive(Debug)]
pub struct MonoFunction {
    pub sym: SymbolId,
    pub sig: ConcreteSignature,
    pub body: Located<MonoExpr>,
}
