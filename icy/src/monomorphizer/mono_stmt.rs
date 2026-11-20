use crate::{
    model::Located,
    monomorphizer::{MonoExpr, concrete_signature::ConcreteSignature},
    resolver::SymbolId,
};

#[derive(Clone, Debug)]
pub enum MonoStmt {
    Expr(MonoExpr),
    Function(MonoFunction),
    LocalFunction(MonoLocalFunction),
    Block(Vec<Located<Self>>),
}

#[derive(Clone, Debug)]
pub struct MonoFunction {
    pub sym: SymbolId,
    pub sig: ConcreteSignature,
    pub body: Located<MonoExpr>,
}

#[derive(Clone, Debug)]
pub struct MonoLocalFunction {
    pub scope_instance: u32,
    pub sym: SymbolId,
    pub instances: Vec<MonoLocalInstance>,
}

#[derive(Clone, Debug)]
pub struct MonoLocalInstance {
    pub sig: ConcreteSignature,
    pub body: Located<MonoExpr>,
}
