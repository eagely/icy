use crate::{
    checker::Constraint,
    model::{Located, Ty, ty::TyVar},
};

pub struct InferCtx {
    next_var: usize,
    pub constraints: Vec<Located<Constraint>>,
    pub pure: bool,
}

impl InferCtx {
    pub fn new() -> Self {
        Self {
            next_var: 0,
            constraints: Vec::new(),
            pure: true,
        }
    }

    pub fn fresh(&mut self) -> Ty {
        Ty::Var(TyVar::fresh(self.fresh_id()))
    }

    pub const fn fresh_id(&mut self) -> usize {
        let v = self.next_var;
        self.next_var += 1;
        v
    }
}
