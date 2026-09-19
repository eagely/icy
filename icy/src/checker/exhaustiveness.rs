use crate::model::Ty;

pub enum Ctor {
    True,
    False,
    Empty,
    Cons,
}

impl Ctor {
    pub const fn arity(&self) -> usize {
        match self {
            Self::True | Self::False | Self::Empty => 0,
            Self::Cons => 2,
        }
    }

    pub fn field_tys(&self, ty: &Ty) -> Vec<Ty> {
        match self {
            Self::Cons => match ty {
                Ty::List { elements } => vec![(**elements).clone(), ty.clone()],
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
        }
    }

    pub fn of(ty: &Ty) -> Option<Vec<Self>> {
        match ty {
            Ty::Bool => Some(vec![Self::True, Self::False]),
            Ty::List { .. } => Some(vec![Self::Empty, Self::Cons]),
            _ => None,
        }
    }
}
