use crate::{model::Located, resolver::SymbolId};
use index_vec::IndexVec;

pub struct Pretty<'a, T>(pub &'a T, pub &'a IndexVec<SymbolId, Located<String>>);
