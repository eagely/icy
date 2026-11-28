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
    Ctor {
        owner: SymbolId,
        variant: SymbolId,
        tag: u32,
    },
    Group {
        patterns: Vec<Located<Self>>,
    },
    Lit(Lit),
    Param(SymbolId),
}
