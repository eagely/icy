use super::Located;
use crate::{
    diagnostics::{ErrorKind, Result},
    err,
    interpreter::{
        builtins::{BuiltinAction, BuiltinFunction},
        env::Env,
    },
    model::{Lit, Token, TokenValue, TypedClause, TypedExpr},
};
use std::{
    cell::RefCell,
    collections::HashMap,
    fmt::{Debug, Display, Formatter},
    path::Path,
    rc::Rc,
};

#[derive(Clone, Debug)]
pub enum Value {
    Literal(Lit),
    None,
    Function {
        clauses: Rc<Vec<TypedClause>>,
        args: Vec<Value>,
        env: Rc<RefCell<Env>>,
    },
    BuiltinFunction {
        function: BuiltinFunction,
    },
    BuiltinAction {
        effect: BuiltinAction,
    },
    Thunk {
        state: Rc<RefCell<ThunkState>>,
    },
    List {
        elements: Vec<Value>,
    },
    Module {
        path: Rc<Path>,
        exports: Rc<HashMap<String, Value>>,
    },
}

#[derive(Clone, Debug)]
pub enum ThunkState {
    Evaluated {
        value: Box<Value>,
    },
    Unevaluated {
        expr: Located<TypedExpr>,
        env: Rc<RefCell<Env>>,
    },
}

impl TryFrom<&Located<Token>> for Value {
    type Error = crate::diagnostics::Error;
    fn try_from(value: &Located<Token>) -> Result<Self> {
        match &value.node.value {
            TokenValue::Literal(literal) => Ok(Self::Literal(literal.clone())),
            TokenValue::None => Ok(Self::None),
            _ => err!(
                ErrorKind::InvalidToken,
                value.loc.clone(),
                "Token could not be converted into a value.",
            ),
        }
    }
}

impl Display for Value {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Literal(literal) => write!(f, "{literal:?}"),
            Self::None => write!(f, "None"),
            Self::Function { clauses, .. } => {
                write!(f, "Function<{:?}>", clauses)
            }
            Self::BuiltinFunction { function } => write!(f, "BuiltinFunction({})", function.name()),
            Self::BuiltinAction { effect } => write!(f, "BuiltinAction({})", effect.name()),
            Self::Thunk { state } => match &*state.borrow() {
                ThunkState::Evaluated { value } => write!(f, "Thunk<Evaluated<{value}>>"),
                ThunkState::Unevaluated { expr, .. } => {
                    write!(f, "Thunk<expression: {expr:?}, ...>")
                }
            },
            Self::List { elements } => {
                write!(
                    f,
                    "List<[{}]>",
                    elements
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
            Self::Module { path, exports } => write!(f, "Module<{path:?}> : {exports:?}"),
        }
    }
}
