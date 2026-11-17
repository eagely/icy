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

/// A fully monomorphized instance of a generic function.
///
/// `ret` is needed here because two uses can agree on argument types but expect different results,
/// for example when only the return type is generic.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Instance {
    pub sym: SymbolId,
    pub args: Vec<MonoTy>,
    pub ret: MonoTy,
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

    // intrinsics
    Cons {
        head: Box<Located<MonoExpr>>,
        tail: Box<Located<MonoExpr>>,
    },
    Print {
        value: Box<Located<MonoExpr>>,
        newline: bool,
    },
    Readln,
    Sleep {
        seconds: Box<Located<MonoExpr>>,
    },
}
