use crate::{
    model::{Type, TypeDef, TypeDefs},
    resolver::Symbols,
};

pub enum Ctor {
    True,
    False,
    Empty,
    Cons,
    Variant { tag: u32, name: String },
}

impl Ctor {
    pub const fn arity(&self) -> usize {
        match self {
            Self::True | Self::False | Self::Empty | Self::Variant { .. } => 0,
            Self::Cons => 2,
        }
    }

    pub fn field_types(&self, ty: &Type) -> Vec<Type> {
        match self {
            Self::Cons => match ty {
                Type::List { elements } => vec![(**elements).clone(), ty.clone()],
                _ => unreachable!("Cons constructor only applies to list types"),
            },
            _ => Vec::new(),
        }
    }

    pub fn render(&self, fields: &[String]) -> String {
        match self {
            Self::True => "true".to_string(),
            Self::False => "false".to_string(),
            Self::Empty => "[]".to_string(),
            Self::Cons => format!("{}:{}", fields[0], fields[1]),
            Self::Variant { name, .. } => name.clone(),
        }
    }

    pub fn of(ty: &Type, defs: &TypeDefs, symbols: &Symbols) -> Option<Vec<Self>> {
        match ty {
            Type::Bool => Some(vec![Self::True, Self::False]),
            Type::List { .. } => Some(vec![Self::Empty, Self::Cons]),
            Type::Named(owner, _) => match defs.get(owner)? {
                TypeDef::Enum { variants, .. } => Some(
                    variants
                        .iter()
                        .enumerate()
                        .map(|(tag, variant)| Self::Variant {
                            tag: tag as u32,
                            name: symbols[*variant].node.clone(),
                        })
                        .collect(),
                ),
                TypeDef::Struct { .. } => None,
            },
            _ => None,
        }
    }
}
