use crate::model::TyVar;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Constraint {
    Addable(TyVar),
    Numeric(TyVar),
}
