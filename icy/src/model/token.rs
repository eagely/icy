use super::{Located, TokenKind, TokenValue};
use crate::{
    diagnostics::{Error, ErrorKind, Result},
    err,
    model::{Lit, LocatedExt as _},
};
use std::fmt::{Debug, Display, Formatter};

#[derive(Clone, Debug)]
pub struct Token {
    pub kind: TokenKind,
    pub value: TokenValue,
}

impl Token {
    pub const fn new(kind: TokenKind, value: TokenValue) -> Self {
        Self { kind, value }
    }
}

impl Display for Located<Token> {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:?}, {:?}, {:?}",
            self.node.kind, self.node.value, self.loc
        )
    }
}

impl TryFrom<&Located<Token>> for String {
    type Error = Error;

    fn try_from(value: &Located<Token>) -> Result<Self> {
        if let TokenValue::Literal(Lit::Str(string)) = &value.node.value {
            Ok(string.clone())
        } else {
            err!(
                ErrorKind::InvalidToken,
                value.loc.clone(),
                format!("This token: '{:?}' was expected to be a string", value.node),
            )
        }
    }
}

impl Located<Token> {
    pub fn expect_ident_name(&self, msg: impl Into<String>) -> Result<Located<String>> {
        if let TokenValue::Ident(name) = &self.node.value {
            Ok(name.clone().at(self.loc.clone()))
        } else {
            err!(ErrorKind::MissingIdentifier, self.loc.clone(), msg)
        }
    }
}
