use super::{Located, Token, TypedExpr};
use std::{path::Path, rc::Rc};

#[derive(Debug)]
pub enum TypedStmt {
    FunctionDeclaration {
        name: Located<Token>,
        types: Vec<Located<Token>>,
    },
    FunctionDefinition {
        name: Located<Token>,
        parameter: Located<Token>,
        body: Located<TypedExpr>,
    },
    Expr {
        expr: Located<TypedExpr>,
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
        body: Located<TypedExpr>,
    },
}
