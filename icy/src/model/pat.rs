use crate::{
    model::{Lit, Located},
    resolver::SymbolId,
};

#[derive(Clone, Debug)]
pub enum Pat {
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
    Param(SymbolId),
}
