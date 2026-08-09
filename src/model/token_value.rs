use crate::model::{Lit, Ty};

#[derive(Clone, Debug, PartialEq)]
pub enum TokenValue {
    Ident(String),
    Literal(Lit),
    Use(String),
    Ty(Ty),
    None,
}
