use crate::{
    checker::Constraint,
    model::{Type, TypeVar},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scheme {
    pub vars: Vec<TypeVar>,
    pub constraints: Vec<Constraint>,
    pub ty: Type,
}

impl Scheme {
    pub const fn mono(ty: Type) -> Self {
        Self {
            vars: Vec::new(),
            constraints: Vec::new(),
            ty,
        }
    }
}
