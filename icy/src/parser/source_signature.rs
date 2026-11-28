use crate::{model::Located, parser::SourceType};
use std::fmt::{Display, Formatter};

#[derive(Clone, Debug)]
pub struct SourceSignature {
    pub params: Vec<Located<SourceType>>,
    pub ret: Located<SourceType>,
}

impl Display for SourceSignature {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        for p in &self.params {
            write!(f, "{} -> ", p.node)?;
        }
        write!(f, "{}", self.ret.node)
    }
}
