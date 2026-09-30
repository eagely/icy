use std::{path::Path, rc::Rc};

use crate::{
    model::{BinOp, Lit, Located, Pat, UnaryOp},
    monomorphizer::MonoTy,
    resolver::SymbolId,
};

#[derive(Clone, Debug)]
pub struct MonoExpr {
    pub kind: MonoExprKind,
    pub ty: MonoTy,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Instance {
    pub sym: SymbolId,
    pub args: Vec<MonoTy>,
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
    Ident(SymbolId),
    Instance(Instance),
    Lit(Lit),
    Param(usize),
    LetIn {
        let_sym: SymbolId,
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
    Path {
        module: Rc<Path>,
        item: Located<String>,
    },
}

impl MonoExpr {
    pub const fn new(kind: MonoExprKind, ty: MonoTy) -> Self {
        Self { kind, ty }
    }
}
