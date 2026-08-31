use std::{
    cell::RefCell,
    collections::HashMap,
    fmt::{Display, Formatter},
    hash::Hash,
    path::Path,
    rc::Rc,
};

#[derive(Clone, Debug)]
pub struct TyVar(Rc<TyVarCell>);

#[derive(Clone, Debug, PartialEq, Eq)]
struct TyVarCell {
    id: usize,
    resolved: RefCell<Option<Ty>>,
}

impl TyVar {
    pub fn fresh(id: usize) -> Self {
        TyVar(Rc::new(TyVarCell {
            id,
            resolved: RefCell::new(None),
        }))
    }

    pub fn resolved(&self) -> Option<Ty> {
        self.0.resolved.borrow().clone()
    }

    pub fn set_resolved(&self, ty: Ty) {
        *self.0.resolved.borrow_mut() = Some(ty);
    }

    pub fn bind(&self, ty: Ty) {
        *self.0.resolved.borrow_mut() = if let Ty::Var(ref v) = ty
            && v.resolved().is_some()
        {
            v.resolved()
        } else {
            Some(ty)
        }
    }
}

impl PartialEq for TyVar {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for TyVar {}

impl Hash for TyVar {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (Rc::as_ptr(&self.0) as usize).hash(state);
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Ty {
    Bool,
    Float,
    Int,
    Str,
    Unit,
    Arrow { param: Box<Self>, ret: Box<Self> },
    Action { ret: Box<Self> },
    List { elements: Box<Self> },
    Module { path: Rc<Path> },
    Var(TyVar),
}

impl Ty {
    pub fn chase(&self) -> Ty {
        match self {
            Ty::Var(v) => match v.resolved() {
                Some(inner) => {
                    let final_ty = inner.chase();
                    v.set_resolved(final_ty.clone());
                    final_ty
                }
                None => self.clone(),
            },
            other => other.clone(),
        }
    }

    pub fn occurs(&self, v: &TyVar) -> bool {
        match self {
            Self::Var(v2) => v == v2,
            Self::Arrow { param, ret } => param.occurs(v) || ret.occurs(v),
            Self::Action { ret } => ret.occurs(v),
            Self::List { elements } => elements.occurs(v),
            _ => false,
        }
    }

    pub fn substitute(&self, mapping: &HashMap<TyVar, Ty>) -> Ty {
        match self {
            Self::Var(v) => mapping.get(&v).cloned().unwrap_or_else(|| self.clone()),
            Self::Arrow { param, ret } => Self::Arrow {
                param: Box::new(param.substitute(mapping)),
                ret: Box::new(ret.substitute(mapping)),
            },
            Self::Action { ret } => Self::Action {
                ret: Box::new(ret.substitute(mapping)),
            },
            Self::List { elements } => Self::List {
                elements: Box::new(elements.substitute(mapping)),
            },
            other => other.clone(),
        }
    }
}

impl Display for Ty {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Int => write!(f, "Int"),
            Self::Bool => write!(f, "Bool"),
            Self::Str => write!(f, "Str"),
            Self::Float => write!(f, "Float"),
            Self::Unit => write!(f, "()"),
            Self::Arrow { param, ret } => match param.as_ref() {
                Self::Arrow { .. } => write!(f, "({param}) -> {ret}"),
                _ => write!(f, "{param} -> {ret}"),
            },
            Self::Action { ret } => write!(f, "Action<{ret}>"),
            Self::List { elements } => write!(f, "List<{elements}>"),
            Self::Module { path } => write!(f, "Module<{path:?}>"),
            Self::Var(v) => write!(f, "'t{v}"),
        }
    }
}

impl Display for TyVar {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "'t{}", self)
    }
}
