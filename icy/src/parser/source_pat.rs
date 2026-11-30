use crate::model::{Lit, Located};

#[derive(Clone, Debug)]
pub enum SourcePat {
    Any,
    EmptyList,
    Cons {
        x: Box<Located<Self>>,
        xs: Box<Located<Self>>,
    },
    Ctor {
        path: Vec<Located<String>>,
    },
    Group {
        patterns: Vec<Located<Self>>,
    },
    Lit(Lit),
    Param(String),
}
