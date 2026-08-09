use crate::model::{Lit, Located};

#[derive(Clone, Debug)]
pub enum Pat {
    Any,
    EmptyList,
    Cons {
        x: Box<Located<Pat>>,
        xs: Box<Located<Pat>>,
    },
    Group {
        patterns: Vec<Located<Self>>,
    },
    Lit {
        value: Lit,
    },
    Param {
        name: String,
    },
}
