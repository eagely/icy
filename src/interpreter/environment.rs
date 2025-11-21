use crate::{
    err,
    error::{Error, ErrorKind, Result},
    interpreter::builtins::{BuiltinEffect, BuiltinFunction},
    model::{Location, Value},
};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

#[derive(Debug)]
pub struct Environment {
    identifiers: HashMap<String, Value>,
    parent: Option<Rc<RefCell<Self>>>,
    pure: bool,
}

pub struct EnvironmentBuilder {
    identifiers: HashMap<String, Value>,
    parent: Option<Rc<RefCell<Environment>>>,
    pure: bool,
}

impl EnvironmentBuilder {
    pub fn identifiers(mut self, identifiers: HashMap<String, Value>) -> Self {
        self.identifiers = identifiers;
        self
    }

    pub fn impure(mut self) -> Self {
        self.pure = false;
        self
    }

    pub fn parent(mut self, parent: Rc<RefCell<Environment>>) -> Self {
        self.parent = Some(parent);
        self
    }

    pub fn build(self) -> Rc<RefCell<Environment>> {
        Rc::new(RefCell::new(Environment {
            identifiers: self.identifiers,
            parent: self.parent,
            pure: self.pure,
        }))
    }
}

impl Default for EnvironmentBuilder {
    fn default() -> Self {
        Self {
            identifiers: HashMap::new(),
            parent: None,
            pure: true,
        }
    }
}

impl Environment {
    pub fn add_builtins(&mut self) {
        self.set(
            "println".to_string(),
            Value::BuiltinFunction {
                function: BuiltinFunction::PrintLn,
            },
        );

        self.set(
            "readln".to_string(),
            Value::BuiltinEffect {
                effect: BuiltinEffect::ReadLn,
            },
        );
    }

    pub fn get_checked(
        &self,
        key: &str,
        location: Rc<Location>,
        caller_is_pure: bool,
    ) -> Result<Value> {
        let value = if let Some(value) = self.identifiers.get(key).cloned() {
            value
        } else if let Some(parent) = &self.parent {
            parent
                .borrow()
                .get_checked(key, location.clone(), self.pure)?
        } else {
            return Err(Error::new(ErrorKind::InvalidIdentifier, location));
        };

        if caller_is_pure {
            match &value {
                Value::BuiltinEffect { .. } | Value::BuiltinFunction { .. } => err!(
                    ErrorKind::DisallowedImpureCall,
                    location,
                    "Attempted to call an impure function or effect from a pure context.",
                ),
                _ => Ok(value),
            }
        } else {
            Ok(value)
        }
    }

    pub fn get(&self, key: &str, location: Rc<Location>) -> Result<Value> {
        self.get_checked(key, location.clone(), self.pure)
    }

    pub fn set(&mut self, key: String, value: Value) {
        self.identifiers.insert(key, value);
    }
}
