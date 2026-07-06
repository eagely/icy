use super::{Located, Token, located::LocatedExt};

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
}

impl LocatedExt<Self> for Expr {
    fn at(self, loc: std::rc::Rc<super::Loc>) -> Located<Self> {
        Located { node: self, loc }
    }
}
