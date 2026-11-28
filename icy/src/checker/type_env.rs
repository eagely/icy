use crate::{checker::Scheme, intrinsics::Intrinsic, model::Type, resolver::SymbolId};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

pub struct TypeEnv {
    pub bindings: HashMap<SymbolId, Scheme>,
    pub parent: Option<Rc<RefCell<Self>>>,
}

impl TypeEnv {
    pub fn root(builtins: &HashMap<&'static str, SymbolId>) -> Rc<RefCell<Self>> {
        let mut bindings = HashMap::new();

        for &intrinsic in Intrinsic::ALL {
            bindings.insert(builtins[intrinsic.name()], intrinsic.scheme());
        }

        Rc::new(RefCell::new(Self {
            bindings: HashMap::new(),
            parent: Some(Rc::new(RefCell::new(Self {
                bindings,
                parent: None,
            }))),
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
