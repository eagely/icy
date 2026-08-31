use crate::model::{Lit, Located, Pat, UnaryOp, ops::BinOp};

#[derive(Clone, Debug)]
pub enum Expr {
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
    Ident {
        name: Located<String>,
    },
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
    Literal {
        value: Located<Lit>,
    },
    Member {
        receiver: Box<Located<Self>>,
        field: Located<String>,
    },
}
