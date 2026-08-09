use super::Ty;
use crate::{checker::Constraint, model::Located};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scheme {
    pub vars: Vec<usize>,
    pub constraints: Vec<Located<Constraint>>,
    pub ty: Ty,
}

impl Scheme {
    pub const fn mono(ty: Ty) -> Self {
        Self {
            vars: Vec::new(),
            constraints: Vec::new(),
            ty,
        }
    }
}
