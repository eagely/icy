use super::{Located, Token};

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
    Identifier {
        token: Located<Token>,
    },
    If {
        branches: Vec<(Located<Self>, Located<Self>)>,
        otherwise: Box<Located<Self>>,
    },
    Lambda {
        param: Located<Token>,
        body: Box<Located<Self>>,
    },
    Literal {
        token: Located<Token>,
    },
    Member {
        receiver: Box<Located<Self>>,
        field: Located<String>,
    },
}
