use crate::checker::Scheme;
use std::{
    collections::HashMap,
    fmt::{Display, Formatter},
    path::Path,
    rc::Rc,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ty {
    Bool,
    Float,
    Int,
    Str,
    Unit,
    Arrow {
        param: Box<Self>,
        ret: Box<Self>,
    },
    Action {
        ret: Box<Self>,
    },
    List {
        elements: Box<Self>,
    },
    Module {
        path: Rc<Path>,
        exports: Rc<HashMap<String, Scheme>>,
    },
    Named {
        name: String,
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
            Self::List { elements } => write!(f, "List<{elements}>"),
            Self::Module { path, exports } => write!(f, "Module<{path:?}> : {exports:?}"),
            Self::Named { name } => write!(f, "{name}"),
            Self::Var(id) => write!(f, "'t{id}"),
        }
    }
}
