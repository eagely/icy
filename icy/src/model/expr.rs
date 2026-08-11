use super::{Located, Token};
use crate::model::Pat;

#[derive(Clone, Debug)]
pub enum Expr {
    Unary {
        op: Located<Token>,
        expr: Box<Located<Self>>,
    },
    Binary {
        left: Box<Located<Self>>,
        op: Located<Token>,
        right: Box<Located<Self>>,
    },
    Call {
        function: Box<Located<Self>>,
        arg: Box<Located<Self>>,
    },
    Ident {
        token: Located<Token>,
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
        token: Located<Token>,
    },
    Member {
        receiver: Box<Located<Self>>,
        field: Located<String>,
    },
}
