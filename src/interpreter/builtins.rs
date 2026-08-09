use crate::{
    diagnostics::{Error, ErrorKind::IoError, Result},
    model::{Lit, Loc, Value},
};
use std::{io::stdin, rc::Rc};

#[derive(Clone, Debug)]
pub enum BuiltinFunction {
    PrintLn,
}

#[derive(Clone, Debug)]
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
                Ok(Value::Literal(Lit::Str(line)))
            }
        }
    }

    pub const fn name(&self) -> &str {
        match self {
            Self::ReadLn => "readln",
        }
    }
}
