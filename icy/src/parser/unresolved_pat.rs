use crate::model::{Lit, Located};

#[derive(Clone, Debug)]
pub enum UnresolvedPat {
    Any,
    EmptyList,
    Cons {
        x: Box<Located<Self>>,
        xs: Box<Located<Self>>,
    },
    Group {
        patterns: Vec<Located<Self>>,
    },
    Lit(Lit),
    Param(String),
}
