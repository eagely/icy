use crate::{
    diagnostics::{Error, ErrorKind, Result},
    error,
    interpreter::builtins::{BuiltinAction, BuiltinFunction},
    model::{Loc, Located, Value},
};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

#[derive(Debug)]
pub struct Env {
    pub idents: HashMap<String, Value>,
    parent: Option<Rc<RefCell<Self>>>,
}

impl Env {
    pub fn root() -> Rc<RefCell<Self>> {
        let mut idents = HashMap::new();
        idents.insert(
            "println".to_string(),
            Value::BuiltinFunction {
                function: BuiltinFunction::PrintLn,
            },
        );
        idents.insert(
            "readln".to_string(),
            Value::BuiltinAction {
                effect: BuiltinAction::ReadLn,
            },
        );
        Rc::new(RefCell::new(Self {
            idents,
            parent: None,
        }))
    }

    pub fn child_of(parent: Rc<RefCell<Self>>) -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self {
            idents: HashMap::new(),
            parent: Some(parent),
        }))
    }

    pub fn get(&self, key: &str, loc: &Rc<Loc>) -> Result<Value> {
        let value = if let Some(value) = self.idents.get(key).cloned() {
            value
        } else if let Some(parent) = &self.parent {
            parent.borrow().get(key, loc)?
        } else {
            return Err(error!(ErrorKind::InvalidIdentifier, loc.clone()));
        };

        Ok(value)
    }

    pub fn set(&mut self, key: String, value: Value) {
        self.idents.insert(key, value);
    }
}
