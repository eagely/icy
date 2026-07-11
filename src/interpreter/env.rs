use crate::{
    diagnostics::{Error, ErrorKind, Result},
    interpreter::builtins::{BuiltinAction, BuiltinFunction},
    model::{Loc, Value},
};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

#[derive(Debug)]
pub struct Env {
    pub identifiers: HashMap<String, Value>,
    parent: Option<Rc<RefCell<Self>>>,
}

pub struct EnvBuilder {
    identifiers: HashMap<String, Value>,
    parent: Option<Rc<RefCell<Env>>>,
}

impl EnvBuilder {
    pub fn root() -> Self {
        let mut env = Self::default();
        env.identifiers.insert(
            "println".to_string(),
            Value::BuiltinFunction {
                function: BuiltinFunction::PrintLn,
            },
        );
        env.identifiers.insert(
            "readln".to_string(),
            Value::BuiltinAction {
                effect: BuiltinAction::ReadLn,
            },
        );
        env
    }
    pub fn parent(mut self, parent: Rc<RefCell<Env>>) -> Self {
        self.parent = Some(parent);
        self
    }

    pub fn build(self) -> Rc<RefCell<Env>> {
        Rc::new(RefCell::new(Env {
            identifiers: HashMap::new(),
            parent: Some(Rc::new(RefCell::new(Env {
                identifiers: self.identifiers,
                parent: self.parent,
            }))),
        }))
    }
}

impl Default for EnvBuilder {
    fn default() -> Self {
        Self {
            identifiers: HashMap::new(),
            parent: None,
        }
    }
}

impl Env {
    pub fn get(&self, key: &str, loc: &Rc<Loc>) -> Result<Value> {
        let value = if let Some(value) = self.identifiers.get(key).cloned() {
            value
        } else if let Some(parent) = &self.parent {
            parent.borrow().get(key, loc)?
        } else {
            return Err(Error::new(ErrorKind::InvalidIdentifier, loc.clone()));
        };

        Ok(value)
    }

    pub fn set(&mut self, key: String, value: Value) {
        self.identifiers.insert(key, value);
    }
}
