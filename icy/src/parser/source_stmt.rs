use crate::{
    model::Located,
    parser::{Clause, SourceExpr, SourceSignature, SourceType},
};
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub enum SourceStmt {
    FunctionDeclaration {
        name: Located<String>,
        signature: SourceSignature,
    },
    FunctionDefinition {
        name: Located<String>,
        clauses: Vec<Clause>,
    },
    Expr(SourceExpr),
    Impure(Vec<Located<Self>>),
    Enum {
        name: Located<String>,
        params: Vec<Located<String>>,
        variants: Vec<Located<String>>,
    },
    Struct {
        name: Located<String>,
        params: Vec<Located<String>>,
        fields: Vec<(Located<String>, Located<SourceType>)>,
    },
    Use {
        path: Located<PathBuf>,
        name: Option<Located<String>>,
        public: bool,
    },
}
