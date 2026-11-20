use crate::{
    model::Located,
    parser::{Clause, UnresolvedExpr},
    resolver::Signature,
};
use std::path::PathBuf;

#[derive(Clone, Debug)]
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
        path: Located<PathBuf>,
        name: Located<String>,
        public: bool,
    },
}
