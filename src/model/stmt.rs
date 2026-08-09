use super::{Expr, Located};
use crate::model::{Clause, Ty};
use std::{path::Path, rc::Rc};

#[derive(Debug)]
pub enum Stmt {
    FunctionDeclaration {
        name: Located<String>,
        types: Vec<Located<Ty>>,
    },
    FunctionDefinition {
        name: Located<String>,
        clauses: Vec<Clause>,
    },
    Expr {
        expr: Located<Expr>,
    },
    Procedure {
        name: Located<String>,
        stmts: Vec<Located<Self>>,
    },
    Use {
        path: Located<Rc<Path>>,
        name: Located<String>,
        public: bool,
    },
    VariableDefinition {
        name: Located<String>,
        body: Located<Expr>,
    },
}
