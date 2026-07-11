use super::Located;
use crate::{
    diagnostics::{ErrorKind, Result},
    err,
    interpreter::{
        builtins::{BuiltinAction, BuiltinFunction},
        env::Env,
    },
    model::{Token, TokenValue, TypedExpr},
};
use std::{
    cell::RefCell,
    collections::HashMap,
    fmt::{Debug, Display, Formatter},
    path::Path,
    rc::Rc,
};

#[derive(Clone)]
pub enum Value {
    Boolean(bool),
    Float(f64),
    Integer(i128),
    None,
    String(String),
    Function {
        parameter: Located<Token>,
        body: Located<TypedExpr>,
        env: Rc<RefCell<Env>>,
    },
    BuiltinFunction {
        function: BuiltinFunction,
    },
    BuiltinAction {
        effect: BuiltinAction,
    },
    Thunk {
        expr: Located<TypedExpr>,
        env: Rc<RefCell<Env>>,
    },
    Module {
        path: Rc<Path>,
        exports: Rc<HashMap<String, Value>>,
    },
}

impl TryFrom<&Located<Token>> for Value {
    type Error = crate::diagnostics::Error;
    fn try_from(value: &Located<Token>) -> Result<Self> {
        match &value.node.value {
            TokenValue::Boolean(boolean) => Ok(Self::Boolean(*boolean)),
            TokenValue::Float(float) => Ok(Self::Float(*float)),
            TokenValue::Integer(integer) => Ok(Self::Integer(*integer)),
            TokenValue::None => Ok(Self::None),
            TokenValue::String(string) => Ok(Self::String(string.clone())),
            _ => err!(
                ErrorKind::InvalidToken,
                value.loc.clone(),
                "Token could not be converted into a value.",
            ),
        }
    }
}

impl Debug for Value {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Boolean(b) => write!(f, "Boolean({b:?})"),
            Self::Float(fl) => write!(f, "Float({fl:?})"),
            Self::Integer(i) => write!(f, "Integer({i:?})"),
            Self::None => write!(f, "None"),
            Self::String(s) => write!(f, "String({s:?})"),
            Self::Function {
                parameter, body, ..
            } => write!(
                f,
                "Function {{ parameter: {parameter:?}, body: {body:?}, ... }}"
            ),
            Self::BuiltinFunction { function } => write!(f, "BuiltinFunction({})", function.name()),
            Self::BuiltinAction { effect } => write!(f, "BuiltinAction({})", effect.name()),
            Self::Thunk { expr, .. } => {
                write!(f, "Thunk {{ expression: {expr:?}, ... }}")
            }
            Self::Module { path, exports } => write!(f, "Module<{path:?}> : {exports:?}"),
        }
    }
}

impl Display for Value {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Boolean(b) => write!(f, "{b}"),
            Self::Float(fl) => write!(f, "{fl}"),
            Self::Integer(i) => write!(f, "{i}"),
            Self::None => write!(f, "None"),
            Self::String(s) => write!(f, "{s}"),
            Self::Function {
                parameter, body, ..
            } => write!(f, "Function<parameter: {parameter}, body: {body:?}, ...>"),
            Self::BuiltinFunction { function } => write!(f, "BuiltinFunction({})", function.name()),
            Self::BuiltinAction { effect } => write!(f, "BuiltinAction({})", effect.name()),
            Self::Thunk { expr, .. } => {
                write!(f, "Thunk<expression: {expr:?}, ...>")
            }
            Self::Module { path, exports } => write!(f, "Module<{path:?}> : {exports:?}"),
        }
    }
}
