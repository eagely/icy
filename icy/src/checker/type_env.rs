use crate::{checker::Scheme, intrinsics::Intrinsic, model::Type, resolver::SymbolId};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

pub struct TypeEnv {
    pub bindings: HashMap<SymbolId, Scheme>,
    pub parent: Option<Rc<RefCell<Self>>>,
}

impl TypeEnv {
    pub fn root(
        intrinsics: &HashMap<Intrinsic, SymbolId>,
        schemes: &HashMap<SymbolId, Scheme>,
    ) -> Rc<RefCell<Self>> {
        let bindings = intrinsics
            .iter()
            .map(|(&intrinsic, &sym)| (sym, intrinsic.scheme()))
            .chain(schemes.iter().map(|(&sym, scheme)| (sym, scheme.clone())))
            .collect();

        Rc::new(RefCell::new(Self {
            bindings,
            parent: None,
        }))
    }

    pub fn child_of(parent: Rc<RefCell<Self>>) -> Rc<RefCell<Self>> {
        Rc::new(RefCell::new(Self {
            bindings: HashMap::new(),
            parent: Some(parent),
        }))
    }

    pub fn get(&self, sym: SymbolId) -> Option<Scheme> {
        self.bindings
            .get(&sym)
            .cloned()
            .or_else(|| self.parent.as_ref().and_then(|p| p.borrow().get(sym)))
    }

    pub fn set(&mut self, sym: SymbolId, scheme: Scheme) {
        self.bindings.insert(sym, scheme);
    }

    pub fn set_mono(&mut self, sym: SymbolId, ty: Type) {
        self.set(sym, Scheme::mono(ty));
    }
}
