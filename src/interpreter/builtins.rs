use crate::diagnostics::ErrorKind::IoError;
use crate::diagnostics::{Error, Result};
use crate::model::{Loc, Value};
use std::io::stdin;
use std::rc::Rc;

#[derive(Clone)]
pub enum BuiltinFunction {
    PrintLn,
}

#[derive(Clone)]
pub enum BuiltinAction {
    ReadLn,
}

impl BuiltinFunction {
    pub fn call(&self, argument: Value, _: Rc<Loc>) -> Result<Value> {
        match self {
            Self::PrintLn => {
                println!("{argument}");
                Ok(argument)
            }
        }
    }

    pub const fn name(&self) -> &str {
        match self {
            Self::PrintLn => "println",
        }
    }
}

impl BuiltinAction {
    pub fn call(&self, loc: Rc<Loc>) -> Result<Value> {
        match self {
            Self::ReadLn => {
                let mut line = String::new();
                stdin()
                    .read_line(&mut line)
                    .map_err(|_| Error::with_help(IoError, loc, "Failed to read line."))?;
                line = line.replace("\r\n", "\n");
                if line.ends_with('\n') {
                    line.pop();
                }
                Ok(Value::String(line))
            }
        }
    }

    pub const fn name(&self) -> &str {
        match self {
            Self::ReadLn => "readln",
        }
    }
}
