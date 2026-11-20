use crate::{
    model::{BinOp, Lit, Located, Pat, UnaryOp},
    resolver::{ResolvedStmt, SymbolId},
};
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub enum ResolvedExpr {
    Unary {
        op: Located<UnaryOp>,
        expr: Box<Located<Self>>,
    },
    Binary {
        left: Box<Located<Self>>,
        op: Located<BinOp>,
        right: Box<Located<Self>>,
    },

    Call {
        function: Box<Located<Self>>,
        arg: Box<Located<Self>>,
    },
    Ident(SymbolId),
    Lit(Lit),
    If {
        branches: Vec<(Located<Self>, Located<Self>)>,
        otherwise: Box<Located<Self>>,
    },
    Lambda {
        pattern: Located<Pat>,
        body: Box<Located<Self>>,
    },
    List {
        elements: Vec<Located<Self>>,
    },
    Block {
        stmts: Vec<Located<ResolvedStmt>>,
        result: Box<Located<Self>>,
    },
    Path {
        module: PathBuf,
        item: Located<String>,
    },
}
