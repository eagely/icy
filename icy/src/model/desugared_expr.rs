use crate::model::{Lit, Located, Pat, Ty, UnaryOp, ops::BinOp};

#[derive(Debug, Clone)]
pub struct CoreExpr {
    pub kind: DesugaredExprKind,
    pub ty: Ty,
}

#[derive(Debug, Clone)]
pub enum DesugaredExprKind {
    Unary {
        op: UnaryOp,
        expr: Box<Located<CoreExpr>>,
    },
    Binary {
        left: Box<Located<CoreExpr>>,
        op: BinOp,
        right: Box<Located<CoreExpr>>,
    },
    Call {
        function: Box<Located<CoreExpr>>,
        args: Vec<Located<CoreExpr>>,
    },
    Ident(String),
    Lit(Lit),
    Param(usize),
    LetIn {
        let_name: Located<String>,
        let_value: Box<Located<CoreExpr>>,
        in_body: Box<Located<CoreExpr>>,
    },
    ExhaustiveMatch {
        branches: Vec<(Located<CoreExpr>, Located<CoreExpr>)>,
    },
    If {
        branches: Vec<(Located<CoreExpr>, Located<CoreExpr>)>,
        otherwise: Box<Located<CoreExpr>>,
    },
    Lambda {
        pattern: Located<Pat>,
        body: Box<Located<CoreExpr>>,
    },
    List {
        elements: Vec<Located<CoreExpr>>,
    },
    Member {
        receiver: Box<Located<CoreExpr>>,
        field: Located<String>,
    },
}

impl CoreExpr {
    pub fn new(kind: DesugaredExprKind, ty: Ty) -> Self {
        Self { kind, ty }
    }
}
