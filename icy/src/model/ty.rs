use crate::{
    diagnostics::{ErrorKind, Result},
    err,
    model::{Lit, Loc},
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    fmt::{Display, Formatter},
    hash::Hash,
    rc::Rc,
};

#[derive(Clone, Debug)]
pub struct TyVar(Rc<TyVarCell>);

#[derive(Clone, Debug, PartialEq, Eq)]
struct TyVarCell {
    resolved: RefCell<Option<Ty>>,
}

impl TyVar {
    pub fn fresh() -> Self {
        Self(Rc::new(TyVarCell {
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
    Var(TyVar),
}

impl Ty {
    pub fn fresh() -> Self {
        Self::Var(TyVar::fresh())
    }
    pub fn chase(&self) -> Self {
        match self {
            Self::Var(v) => v.resolved().map_or_else(
                || self.clone(),
                |inner| {
                    let final_ty = inner.chase();
                    v.set_resolved(final_ty.clone());
                    final_ty
                },
            ),
            other => other.clone(),
        }
    }

    pub fn zonk(&self) -> Self {
        match self.chase() {
            Self::Var(v) => Self::Var(v),
            Self::Arrow { param, ret } => Self::Arrow {
                param: Box::new(Self::zonk(&param)),
                ret: Box::new(Self::zonk(&ret)),
            },
            Self::Action { ret } => Self::Action {
                ret: Box::new(Self::zonk(&ret)),
            },
            Self::List { elements } => Self::List {
                elements: Box::new(Self::zonk(&elements)),
            },
            other => other,
        }
    }

    /// Basically `is_impure`
    pub fn contains_action(&self) -> bool {
        match self.zonk() {
            Self::Action { .. } => true,
            Self::Arrow { param, ret } => param.contains_action() || ret.contains_action(),
            Self::List { elements } => elements.contains_action(),
            _ => false,
        }
    }

    /// Replaces every `Action<T>` in this type with `T`, recursively.
    ///
    /// The checker guarantees that actions are only used in impure environments,
    /// so information about whether a function is an action or not is not necessary for later stages.
    pub fn erase_actions(&self) -> Self {
        match self.chase() {
            Self::Action { ret } => ret.erase_actions(),
            Self::Arrow { param, ret } => Self::Arrow {
                param: Box::new(param.erase_actions()),
                ret: Box::new(ret.erase_actions()),
            },
            Self::List { elements } => Self::List {
                elements: Box::new(elements.erase_actions()),
            },
            other => other,
        }
    }

    pub fn unify(&self, with: &Self, loc: Loc) -> Result<()> {
        match (self.zonk(), with.zonk()) {
            (Self::Var(v1), Self::Var(v2)) if v1 == v2 => Ok(()),
            (Self::Var(v), ty) | (ty, Self::Var(v)) => {
                if ty.occurs(&v) {
                    err!(ErrorKind::InfiniteType, loc)
                } else {
                    v.bind(ty);
                    Ok(())
                }
            }
            (Self::Int, Self::Int)
            | (Self::Bool, Self::Bool)
            | (Self::Str, Self::Str)
            | (Self::Float, Self::Float)
            | (Self::Unit, Self::Unit) => Ok(()),
            (Self::Arrow { param: p1, ret: r1 }, Self::Arrow { param: p2, ret: r2 }) => {
                p1.unify(&p2, loc)?;
                r1.unify(&r2, loc)
            }
            (Self::Action { ret: r1 }, Self::Action { ret: r2 }) => r1.unify(&r2, loc),
            (Self::List { elements: e1 }, Self::List { elements: e2 }) => e1.unify(&e2, loc),
            (t1, t2) => err!(
                ErrorKind::TypeMismatch,
                loc,
                format!("Mismatched types, expected {t1}, found {t2}"),
            ),
        }
    }

    pub fn free_vars(&self, out: &mut HashSet<TyVar>) {
        match self.zonk() {
            Self::Var(v) => {
                out.insert(v);
            }
            Self::Arrow { param, ret } => {
                param.free_vars(out);
                ret.free_vars(out);
            }
            Self::Action { ret } => {
                ret.free_vars(out);
            }
            Self::List { elements } => {
                elements.free_vars(out);
            }
            _ => {}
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

    pub fn substitute(&self, mapping: &HashMap<TyVar, Self>) -> Self {
        match self {
            Self::Var(v) => mapping.get(v).cloned().unwrap_or_else(|| self.clone()),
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

impl From<&Lit> for Ty {
    fn from(value: &Lit) -> Self {
        match value {
            Lit::Bool(_) => Self::Bool,
            Lit::Float(_) => Self::Float,
            Lit::Int(_) => Self::Int,
            Lit::Str(_) => Self::Str,
            Lit::Unit => Self::Unit,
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
            Self::Var(_) => write!(f, "'t"),
        }
    }
}
