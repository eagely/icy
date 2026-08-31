use crate::{
    checker::{InferCtx, Scheme},
    model::{Ty, ty::TyVar},
};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

pub struct TyEnv {
    pub bindings: HashMap<String, Scheme>,
    pub parent: Option<Rc<RefCell<Self>>>,
}

impl TyEnv {
    pub fn root(ctx: &mut InferCtx) -> Rc<RefCell<Self>> {
        let mut bindings = HashMap::new();
        let v = TyVar::fresh(ctx.fresh_id());
        bindings.insert(
            "println".to_string(),
            Scheme {
                vars: vec![v.clone()],
                constraints: Vec::new(),
                ty: Ty::Arrow {
                    param: Box::new(Ty::Var(v.clone())),
                    ret: Box::new(Ty::Var(v)),
                },
            },
        );
        bindings.insert(
            "readln".to_string(),
            Scheme::mono(Ty::Action {
                ret: Box::new(Ty::Str),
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

    pub fn get(&self, name: &str) -> Option<Scheme> {
        self.bindings
            .get(name)
            .cloned()
            .or_else(|| self.parent.as_ref().and_then(|p| p.borrow().get(name)))
    }

    pub fn set(&mut self, name: String, scheme: Scheme) {
        self.bindings.insert(name, scheme);
    }

    pub fn set_mono(&mut self, name: String, ty: Ty) {
        self.set(name, Scheme::mono(ty));
    }
}
