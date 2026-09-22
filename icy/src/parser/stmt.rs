use crate::{
    model::{Located, Ty},
    parser::{Clause, Expr},
};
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
    Expr(Expr),
    Impure(Vec<Located<Self>>),
    Use {
        path: Located<Rc<Path>>,
        name: Located<String>,
        public: bool,
    },
}
