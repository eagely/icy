use crate::{
    checker::TypedExpr,
    model::{Located, Pat},
};

#[derive(Clone, Debug)]
pub struct TypedClause {
    pub patterns: Vec<Located<Pat>>,
    pub body: Located<TypedExpr>,
}
