use crate::model::{Lit, Located, Pat, Ty, UnaryOp, ops::BinOp};

#[derive(Debug, Clone)]
pub struct CirExpr {
    pub kind: CirExprKind,
    pub ty: Ty,
}

#[derive(Debug, Clone)]
pub enum CirExprKind {
    Unary {
        op: UnaryOp,
        expr: Box<Located<CirExpr>>,
    },
    Binary {
        left: Box<Located<CirExpr>>,
        op: BinOp,
        right: Box<Located<CirExpr>>,
    },
    Call {
        function: Box<Located<CirExpr>>,
        args: Vec<Located<CirExpr>>,
    },
    Ident(String),
    Lit(Lit),
    Param(usize),
    LetIn {
        let_name: Located<String>,
        let_value: Box<Located<CirExpr>>,
        in_body: Box<Located<CirExpr>>,
    },
    ExhaustiveMatch {
        branches: Vec<(Located<CirExpr>, Located<CirExpr>)>,
    },
    If {
        branches: Vec<(Located<CirExpr>, Located<CirExpr>)>,
        otherwise: Box<Located<CirExpr>>,
    },
    Lambda {
        pattern: Located<Pat>,
        body: Box<Located<CirExpr>>,
    },
    List {
        elements: Vec<Located<CirExpr>>,
    },
    IsNil(Box<Located<CirExpr>>),
    Head(Box<Located<CirExpr>>),
    Tail(Box<Located<CirExpr>>),
    Member {
        receiver: Box<Located<CirExpr>>,
        field: Located<String>,
    },
}

impl CirExpr {
    pub const fn new(kind: CirExprKind, ty: Ty) -> Self {
        Self { kind, ty }
    }
}
