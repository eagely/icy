use crate::model::Type;
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub enum Symbol {
    Function,
    Module { path: PathBuf },
    Param,

    Enum,
    Variant { tag: u32 },
    Struct,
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
            Self::Enum => "enum",
            Self::Variant { .. } => "enum variant",
            Self::Struct => "struct",
            Self::Field => "struct field",
            Self::BuiltinType(_) => "builtin type",
        }
    }
}
