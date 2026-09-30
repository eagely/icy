use crate::{
    model::Located,
    parser::{Clause, UnresolvedExpr},
    resolver::Signature,
};
use std::{path::Path, rc::Rc};

#[derive(Debug)]
pub enum UnresolvedStmt {
    FunctionDeclaration {
        name: Located<String>,
        signature: Signature,
    },
    FunctionDefinition {
        name: Located<String>,
        clauses: Vec<Clause>,
    },
    Expr(UnresolvedExpr),
    Impure(Vec<Located<Self>>),
    Use {
        path: Located<Rc<Path>>,
        name: Located<String>,
        public: bool,
    },
}
