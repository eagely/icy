use crate::{
    model::{BinOp, Lit, Located, UnaryOp},
    parser::{UnresolvedPat, UnresolvedStmt},
};

#[derive(Clone, Debug)]
pub enum UnresolvedExpr {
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
    Ident(String),
    Lit(Lit),
    If {
        branches: Vec<(Located<Self>, Located<Self>)>,
        otherwise: Box<Located<Self>>,
    },
    Lambda {
        pattern: Located<UnresolvedPat>,
        body: Box<Located<Self>>,
    },
    List {
        elements: Vec<Located<Self>>,
    },
    Block {
        stmts: Vec<Located<UnresolvedStmt>>,
        result: Box<Located<Self>>,
    },
    Path {
        segments: Vec<Located<String>>,
        item: Located<String>,
    },
}
