use crate::{
    model::{BinOp, Lit, Located, UnaryOp},
    parser::{SourcePat, SourceStmt},
};

#[derive(Clone, Debug)]
pub enum SourceExpr {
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
        pattern: Located<SourcePat>,
        body: Box<Located<Self>>,
    },
    List {
        elements: Vec<Located<Self>>,
    },
    StructLit {
        name: Located<String>,
        fields: Vec<(Located<String>, Located<Self>)>,
    },
    Block {
        stmts: Vec<Located<SourceStmt>>,
        result: Box<Located<Self>>,
    },
    Path {
        segments: Vec<Located<String>>,
        item: Located<String>,
    },
}
