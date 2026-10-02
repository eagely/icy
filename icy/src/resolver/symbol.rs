use std::{path::Path, rc::Rc};

#[derive(Debug, Clone)]
pub enum Symbol {
    Function,
    Module { path: Rc<Path> },
    Param,
}

impl Symbol {
    pub const fn describe(&self) -> &'static str {
        match self {
            Self::Function => "function",
            Self::Module { .. } => "module",
            Self::Param => "local variable",
        }
    }
}
