use crate::error::{Error, Result};
use crate::model::{Location, Value};
use std::io::stdin;
use std::rc::Rc;

#[derive(Clone)]
pub enum BuiltinFunction {
    PrintLn,
}

#[derive(Clone)]
pub enum BuiltinEffect {
    ReadLn,
}

impl BuiltinFunction {
    pub fn call(&self, argument: Value, _: Rc<Location>) -> Result<Value> {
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

impl BuiltinEffect {
    pub fn call(&self, location: Rc<Location>) -> Result<Value> {
        match self {
            Self::ReadLn => {
                let mut line = String::new();
                stdin().read_line(&mut line).map_err(|_| {
                    Error::with_help(
                        crate::error::ErrorKind::IoError,
                        location,
                        "Failed to read line.",
                    )
                })?;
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
