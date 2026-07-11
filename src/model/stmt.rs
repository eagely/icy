use super::{Expr, Located, Token};
use std::{path::Path, rc::Rc};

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
        path: Located<Rc<Path>>,
        name: String,
        public: bool,
    },
    VariableDefinition {
        name: Located<Token>,
        body: Located<Expr>,
    },
}
