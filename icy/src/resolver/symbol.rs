use super::{ModuleInterface, SymbolId};
use crate::{
    intrinsics::Intrinsic,
    model::{Loc, Located, LocatedExt as _, Type},
};
use oxc_index::IndexVec;
use std::{collections::HashMap, rc::Rc};

pub type Symbols = IndexVec<SymbolId, Located<String>>;

#[derive(Debug, Clone)]
pub(super) struct SymbolInfo {
    pub(super) kind: Symbol,
    pub(super) members: HashMap<String, SymbolId>,
}

#[derive(Debug, Clone)]
pub enum Symbol {
    Function,
    Module { interface: Rc<ModuleInterface> },
    Param,

    Enum { arity: usize },
    Variant { tag: u32 },
    Struct { arity: usize },
    Field,

    BuiltinType(BuiltinType),
}

#[derive(Debug, Clone, Copy)]
pub enum BuiltinType {
    Bool,
    Float,
    Int,
    Str,
}

impl BuiltinType {
    pub const ALL: [Self; 4] = [Self::Bool, Self::Float, Self::Int, Self::Str];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Bool => "Bool",
            Self::Float => "Float",
            Self::Int => "Int",
            Self::Str => "Str",
        }
    }

    pub const fn to_type(self) -> Type {
        match self {
            Self::Bool => Type::Bool,
            Self::Float => Type::Float,
            Self::Int => Type::Int,
            Self::Str => Type::Str,
        }
    }
}

impl Symbol {
    pub const fn describe(&self) -> &'static str {
        match self {
            Self::Function => "function",
            Self::Module { .. } => "module",
            Self::Param => "local variable",
            Self::Enum { .. } => "enum",
            Self::Variant { .. } => "enum variant",
            Self::Struct { .. } => "struct",
            Self::Field => "struct field",
            Self::BuiltinType(_) => "builtin type",
        }
    }
}

pub struct SymbolTable {
    pub names: Symbols,
    pub(super) info: HashMap<SymbolId, SymbolInfo>,
    pub(super) builtins: HashMap<&'static str, SymbolId>,
    pub intrinsics: HashMap<Intrinsic, SymbolId>,
}

impl SymbolTable {
    pub fn new() -> Self {
        let mut table = Self {
            names: IndexVec::new(),
            info: HashMap::new(),
            builtins: HashMap::new(),
            intrinsics: HashMap::new(),
        };

        for &intrinsic in Intrinsic::ALL {
            let sym = table.insert(intrinsic.name().to_string(), Symbol::Function, Loc::zero());
            table.builtins.insert(intrinsic.name(), sym);
            table.intrinsics.insert(intrinsic, sym);
        }
        for builtin in BuiltinType::ALL {
            let sym = table.insert(
                builtin.name().to_string(),
                Symbol::BuiltinType(builtin),
                Loc::zero(),
            );
            table.builtins.insert(builtin.name(), sym);
        }

        table
    }

    pub(super) fn insert(&mut self, name: String, kind: Symbol, loc: Loc) -> SymbolId {
        let id = self.names.push(name.at(loc));
        self.info.insert(
            id,
            SymbolInfo {
                kind,
                members: HashMap::new(),
            },
        );
        id
    }
}
