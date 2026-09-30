use crate::{checker::GenericSignature, cir::CirExpr, model::Located, resolver::SymbolId};

#[derive(Debug)]
pub enum CirStmt {
    Expr(CirExpr),
    Function(CirFunction),
    Block(Vec<Located<Self>>),
}

#[derive(Debug)]
pub struct CirFunction {
    pub sym: SymbolId,
    pub sig: GenericSignature,
    pub body: Located<CirExpr>,
}
