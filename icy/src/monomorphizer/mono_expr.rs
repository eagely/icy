use crate::{
    model::{BinOp, Lit, Located, Pat, UnaryOp},
    monomorphizer::MonoTy,
};

#[derive(Clone, Debug)]
pub struct MonoExpr {
    pub kind: MonoExprKind,
    pub ty: MonoTy,
}

#[derive(Clone, Debug)]
pub enum MonoExprKind {
    Unary {
        op: UnaryOp,
        expr: Box<Located<MonoExpr>>,
    },
    Binary {
        left: Box<Located<MonoExpr>>,
        op: BinOp,
        right: Box<Located<MonoExpr>>,
    },
    Call {
        function: Box<Located<MonoExpr>>,
        args: Vec<Located<MonoExpr>>,
    },
    Ident(String),
    Lit(Lit),
    Param(usize),
    LetIn {
        let_name: Located<String>,
        let_value: Box<Located<MonoExpr>>,
        in_body: Box<Located<MonoExpr>>,
    },
    ExhaustiveMatch {
        branches: Vec<(Located<MonoExpr>, Located<MonoExpr>)>,
    },
    If {
        branches: Vec<(Located<MonoExpr>, Located<MonoExpr>)>,
        otherwise: Box<Located<MonoExpr>>,
    },
    Lambda {
        pattern: Located<Pat>,
        body: Box<Located<MonoExpr>>,
    },
    List {
        elements: Vec<Located<MonoExpr>>,
    },
    IsNil(Box<Located<MonoExpr>>),
    Head(Box<Located<MonoExpr>>),
    Tail(Box<Located<MonoExpr>>),
    Member {
        receiver: Box<Located<MonoExpr>>,
        field: Located<String>,
    },
}

impl MonoExpr {
    pub const fn new(kind: MonoExprKind, ty: MonoTy) -> Self {
        Self { kind, ty }
    }
}
