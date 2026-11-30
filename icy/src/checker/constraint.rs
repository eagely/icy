use crate::model::TypeVar;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Constraint {
    Addable(TypeVar),
    Numeric(TypeVar),
    Sized(TypeVar),
}
