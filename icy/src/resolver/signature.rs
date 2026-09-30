use crate::model::{Located, Ty};

#[derive(Clone, Debug)]
pub struct Signature {
    pub params: Vec<Located<Ty>>,
    pub ret: Located<Ty>,
}
