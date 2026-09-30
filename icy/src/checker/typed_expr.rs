use std::{path::Path, rc::Rc};

use crate::{
    model::{BinOp, Lit, Located, Pat, Ty, UnaryOp},
    resolver::SymbolId,
};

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
    Path {
        module: Rc<Path>,
        item: Located<String>,
    },
}
