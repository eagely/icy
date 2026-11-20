use std::{path::Path, rc::Rc};

use crate::{
    model::{BinOp, Lit, Located, Pat, UnaryOp},
    monomorphizer::{MonoStmt, MonoTy},
    resolver::SymbolId,
};

#[derive(Clone, Debug)]
pub struct MonoExpr {
    pub kind: MonoExprKind,
    pub ty: MonoTy,
}

/// A specialized instance of a generic function.
///
/// `ret` is needed here because two uses can agree on argument types but expect different result types,
/// for example when returning an empty list.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Instance {
    pub sym: SymbolId,
    pub args: Vec<MonoTy>,
    pub ret: MonoTy,
}

/// Identifies a compiled local function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LocalKey {
    pub sym: SymbolId,
    /// The instance of the enclosing scope.
    ///
    /// There is a unique instance for each specialized type of the enclosing scope.
    pub scope_instance: u32,
    /// The specialized type of the local function itself.
    pub specialization: u32,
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
    LocalRef(LocalKey),
    LocalZeroArgCall(LocalKey),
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
    Block {
        stmts: Vec<Located<MonoStmt>>,
        result: Box<Located<MonoExpr>>,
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
