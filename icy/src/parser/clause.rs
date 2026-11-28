use crate::{
    model::Located,
    parser::{SourceExpr, SourcePat},
};

#[derive(Clone, Debug)]
pub struct Clause {
    pub patterns: Vec<Located<SourcePat>>,
    pub body: Located<SourceExpr>,
}
