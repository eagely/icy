use crate::{checker::GenericSignature, cir::CirExpr, model::Located, resolver::SymbolId};

#[derive(Debug, Clone)]
pub enum CirStmt {
    Expr(CirExpr),
    Function(CirFunction),
    Block(Vec<Located<Self>>),
}

#[derive(Debug, Clone)]
pub struct CirFunction {
    pub sym: SymbolId,
    pub sig: GenericSignature,
    pub body: Located<CirExpr>,
}
