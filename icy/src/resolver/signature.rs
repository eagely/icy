use crate::model::{Located, Type};

#[derive(Clone, Debug)]
pub struct Signature {
    pub params: Vec<Located<Type>>,
    pub ret: Located<Type>,
}
