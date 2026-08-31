use crate::model::ty::TyVar;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Constraint {
    Addable(TyVar),
}
