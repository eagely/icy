use crate::{
    diagnostics::{Error, ErrorKind, Result},
    err,
    interpreter::builtins::{BuiltinAction, BuiltinFunction},
    model::{Loc, Value},
};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

#[derive(Debug)]
pub struct Env {
    identifiers: HashMap<String, Value>,
    parent: Option<Rc<RefCell<Self>>>,
    pure: bool,
}

pub struct EnvBuilder {
    identifiers: HashMap<String, Value>,
    parent: Option<Rc<RefCell<Env>>>,
    pure: bool,
}

impl EnvBuilder {
    pub fn identifiers(mut self, identifiers: HashMap<String, Value>) -> Self {
        self.identifiers = identifiers;
        self
    }

    pub const fn impure(mut self) -> Self {
        self.pure = false;
        self
    }

    pub fn parent(mut self, parent: Rc<RefCell<Env>>) -> Self {
        self.parent = Some(parent);
        self
    }

    pub fn build(self) -> Rc<RefCell<Env>> {
        Rc::new(RefCell::new(Env {
            identifiers: self.identifiers,
            parent: self.parent,
            pure: self.pure,
        }))
    }
}

impl Default for EnvBuilder {
    fn default() -> Self {
        Self {
            identifiers: HashMap::new(),
            parent: None,
            pure: true,
        }
    }
}

impl Env {
    pub fn add_builtins(&mut self) {
        self.set(
            "println".to_string(),
            Value::BuiltinFunction {
                function: BuiltinFunction::PrintLn,
            },
        );

        self.set(
            "readln".to_string(),
            Value::BuiltinAction {
                effect: BuiltinAction::ReadLn,
            },
        );
    }

    pub fn get_checked(&self, key: &str, loc: &Rc<Loc>, caller_is_pure: bool) -> Result<Value> {
        let value = if let Some(value) = self.identifiers.get(key).cloned() {
            value
        } else if let Some(parent) = &self.parent {
            parent.borrow().get_checked(key, loc, self.pure)?
        } else {
            return Err(Error::new(ErrorKind::InvalidIdentifier, loc.clone()));
        };

        if caller_is_pure {
            match &value {
                Value::BuiltinAction { .. } | Value::BuiltinFunction { .. } => err!(
                    ErrorKind::DisallowedImpureCall,
                    loc.clone(),
                    "Attempted to call an impure function or effect from a pure context.",
                ),
                _ => Ok(value),
            }
        } else {
            Ok(value)
        }
    }

    pub fn get(&self, key: &str, loc: &Rc<Loc>) -> Result<Value> {
        self.get_checked(key, loc, self.pure)
    }

    pub fn set(&mut self, key: String, value: Value) {
        self.identifiers.insert(key, value);
    }
}
