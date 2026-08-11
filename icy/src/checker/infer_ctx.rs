use crate::{
    checker::Constraint,
    model::{Located, Ty},
};
use std::collections::HashMap;

pub struct InferCtx {
    next_var: usize,
    pub subst: HashMap<usize, Ty>,
    pub constraints: Vec<Located<Constraint>>,
    pub pure: bool,
}

impl InferCtx {
    pub fn new() -> Self {
        Self {
            next_var: 0,
            subst: HashMap::new(),
            constraints: Vec::new(),
            pure: true,
        }
    }

    pub const fn fresh(&mut self) -> Ty {
        let v = self.next_var;
        self.next_var += 1;
        Ty::Var(v)
    }

    pub const fn fresh_id(&mut self) -> usize {
        let v = self.next_var;
        self.next_var += 1;
        v
    }
}
