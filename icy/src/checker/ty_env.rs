use crate::{checker::Scheme, model::Ty, resolver::SymbolId};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

pub struct TyEnv {
    pub bindings: HashMap<SymbolId, Scheme>,
    pub parent: Option<Rc<RefCell<Self>>>,
}

impl TyEnv {
    pub fn root(builtins: &HashMap<&'static str, SymbolId>) -> Rc<RefCell<Self>> {
        let mut bindings = HashMap::new();

        bindings.insert(
            builtins["print"],
            Scheme::mono(Ty::Arrow {
                param: Box::new(Ty::Str),
                ret: Box::new(Ty::Unit),
            }),
        );
        bindings.insert(
            builtins["println"],
            Scheme::mono(Ty::Arrow {
                param: Box::new(Ty::Str),
                ret: Box::new(Ty::Unit),
            }),
        );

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

    pub fn set_mono(&mut self, sym: SymbolId, ty: Ty) {
        self.set(sym, Scheme::mono(ty));
    }
}
