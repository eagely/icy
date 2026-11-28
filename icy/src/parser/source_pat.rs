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
        segments: Vec<Located<String>>,
        item: Located<String>,
    },
    Group {
        patterns: Vec<Located<Self>>,
    },
    Lit(Lit),
    Param(String),
}
