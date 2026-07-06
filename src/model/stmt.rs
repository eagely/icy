use super::{Expr, Located, Token, located::LocatedExt};

#[derive(Debug)]
pub enum Stmt {
    FunctionDeclaration {
        name: Located<Token>,
        types: Vec<Located<Token>>,
    },
    FunctionDefinition {
        name: Located<Token>,
        parameter: Located<Token>,
        body: Located<Expr>,
    },
    Expr {
        expr: Located<Expr>,
    },
    Procedure {
        name: Located<Token>,
        stmts: Vec<Located<Self>>,
    },
    Use {
        path: Vec<Located<Token>>,
    },
    VariableDefinition {
        name: Located<Token>,
        body: Located<Expr>,
    },
}

impl LocatedExt<Self> for Stmt {
    fn at(self, loc: std::rc::Rc<super::Loc>) -> super::Located<Self> {
        Located { node: self, loc }
    }
}
