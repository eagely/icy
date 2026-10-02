use crate::model::{Located, Ty};
use std::fmt::{Display, Formatter};

#[derive(Clone, Debug)]
pub struct Signature {
    pub params: Vec<Located<Ty>>,
    pub ret: Located<Ty>,
}

impl Display for Signature {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        for p in &self.params {
            write!(f, "{} -> ", p.node)?;
        }
        write!(f, "{}", self.ret.node)
    }
}
