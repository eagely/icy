use crate::{checker::Constraint, model::Located};

pub struct InferCtx {
    pub constraints: Vec<Located<Constraint>>,
    pub pure: bool,
}

impl InferCtx {
    pub const fn new() -> Self {
        Self {
            constraints: Vec::new(),
            pure: true,
        }
    }
}
