use crate::model::{Located, Ty, TypedExpr, typed_clause::TypedClause};
use std::{path::Path, rc::Rc};

#[derive(Debug)]
pub enum TypedStmt {
    FunctionDefinition {
        name: Located<String>,
        clauses: Vec<TypedClause>,
        ty: Ty,
    },
    Expr {
        expr: Located<TypedExpr>,
    },
    Impure {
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
