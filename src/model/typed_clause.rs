use crate::model::{Located, Pat, TypedExpr};

#[derive(Clone, Debug)]
pub struct TypedClause {
    pub patterns: Vec<Located<Pat>>,
    pub body: Located<TypedExpr>,
}
