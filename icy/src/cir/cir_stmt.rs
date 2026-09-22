use crate::{
    cir::CirExpr,
    model::{Located, Ty},
};

pub struct CirFunction {
    pub name: Located<String>,
    pub body: Located<CirExpr>,
    pub param_types: Vec<Ty>,
    pub ret_ty: Ty,
}

pub enum CirStmt {
    Expr(CirExpr),
    Function(CirFunction),
    Block(Vec<Located<Self>>),
}
