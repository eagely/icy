use crate::model::Loc;
use std::{path::Path, rc::Rc};

#[derive(Debug, Clone)]
pub struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    pub loc: Loc,
    pub public: bool,
}

#[derive(Debug, Clone)]
pub enum SymbolKind {
    Function,
    Module { path: Rc<Path> },
    Param,
}

impl SymbolKind {
    pub const fn describe(&self) -> &'static str {
        match self {
            Self::Function => "function",
            Self::Module { .. } => "module",
            Self::Param => "local variable",
        }
    }
}
