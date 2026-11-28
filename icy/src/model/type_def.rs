use crate::{model::Type, resolver::SymbolId};
use std::collections::HashMap;

pub type TypeDefs = HashMap<SymbolId, TypeDef>;

#[derive(Clone, Debug)]
pub enum TypeDef {
    Struct { fields: Vec<(SymbolId, Type)> },
    Enum { variants: Vec<SymbolId> },
}
