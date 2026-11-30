use crate::resolver::SymbolId;
use std::{collections::HashMap, rc::Rc};

#[derive(Debug, Default)]
pub struct ModuleInterface {
    pub items: HashMap<String, SymbolId>,
    pub modules: HashMap<String, Rc<Self>>,
}
