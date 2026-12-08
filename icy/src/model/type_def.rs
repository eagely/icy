use crate::{
    model::{Type, TypeVar},
    resolver::SymbolId,
};
use std::collections::HashMap;

pub type TypeDefs = HashMap<SymbolId, TypeDef>;

#[derive(Clone, Debug)]
pub enum TypeDef {
    Struct {
        params: Vec<TypeVar>,
        fields: Vec<(SymbolId, Type)>,
    },
    Enum {
        params: Vec<TypeVar>,
        variants: Vec<SymbolId>,
    },
}

impl TypeDef {
    pub fn params(&self) -> &[TypeVar] {
        match self {
            Self::Struct { params, .. } | Self::Enum { params, .. } => params,
        }
    }
}
