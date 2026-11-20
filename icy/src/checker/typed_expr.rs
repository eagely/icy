use crate::{
    checker::TypedStmt,
    model::{BinOp, Lit, Located, Pat, Ty, UnaryOp},
    resolver::SymbolId,
};
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct TypedExpr {
    pub kind: TypedExprKind,
    pub ty: Ty,
}

#[derive(Clone, Debug)]
pub enum TypedExprKind {
    Unary {
        op: UnaryOp,
        expr: Box<Located<TypedExpr>>,
    },
    Binary {
        left: Box<Located<TypedExpr>>,
        op: BinOp,
        right: Box<Located<TypedExpr>>,
    },
    Call {
        function: Box<Located<TypedExpr>>,
        arg: Box<Located<TypedExpr>>,
    },
    Ident(SymbolId),
    Lit(Lit),
    If {
        branches: Vec<(Located<TypedExpr>, Located<TypedExpr>)>,
        otherwise: Box<Located<TypedExpr>>,
    },
    Lambda {
        pattern: Located<Pat>,
        body: Box<Located<TypedExpr>>,
    },
    List {
        elements: Vec<Located<TypedExpr>>,
    },
    Block {
        stmts: Vec<Located<TypedStmt>>,
        result: Box<Located<TypedExpr>>,
    },
    Path {
        module: PathBuf,
        item: Located<String>,
    },
}

impl TypedExpr {
    pub const fn new(kind: TypedExprKind, ty: Ty) -> Self {
        Self { kind, ty }
    }
}
