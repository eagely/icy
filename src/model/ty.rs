use std::{
    collections::HashMap,
    fmt::{Display, Formatter},
    path::Path,
    rc::Rc,
};

use crate::checker::Scheme;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ty {
    Int,
    Bool,
    Str,
    Float,
    Unit,
    Arrow {
        param: Box<Self>,
        ret: Box<Self>,
    },
    Action {
        ret: Box<Self>,
    },
    Module {
        path: Rc<Path>,
        exports: Rc<HashMap<String, Scheme>>,
    },
    Var(usize),
}

impl Display for Ty {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Int => write!(f, "Int"),
            Self::Bool => write!(f, "Bool"),
            Self::Str => write!(f, "Str"),
            Self::Float => write!(f, "Float"),
            Self::Unit => write!(f, "()"),
            Self::Arrow { param, ret } => match param.as_ref() {
                Self::Arrow { .. } => write!(f, "({param}) -> {ret}"),
                _ => write!(f, "{param} -> {ret}"),
            },
            Self::Action { ret } => write!(f, "Action<{ret}>"),
            Self::Module { path, exports } => write!(f, "Module<{path:?}> : {exports:?}"),
            Self::Var(id) => write!(f, "'t{id}"),
        }
    }
}
