use super::{Located, TypedExpr};
use crate::model::typed_clause::TypedClause;
use std::{path::Path, rc::Rc};

#[derive(Debug)]
pub enum TypedStmt {
    FunctionDefinition {
        name: Located<String>,
        clauses: Vec<TypedClause>,
    },
    Expr {
        expr: Located<TypedExpr>,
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
        body: Located<TypedExpr>,
    },
}
