use crate::{
    diagnostics::{ErrorKind, Result},
    err,
    model::{Lit, Loc},
    resolver::{SymbolId, Symbols},
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    fmt::{Display, Formatter},
    hash::Hash,
    rc::Rc,
};

#[derive(Clone, Debug)]
pub struct TypeVar(Rc<TypeVarCell>);

#[derive(Clone, Debug, PartialEq, Eq)]
struct TypeVarCell {
    resolved: RefCell<Option<Type>>,
}

impl TypeVar {
    pub fn fresh() -> Self {
        Self(Rc::new(TypeVarCell {
            resolved: RefCell::new(None),
        }))
    }

    pub fn resolved(&self) -> Option<Type> {
        self.0.resolved.borrow().clone()
    }

    pub fn root(&self) -> Self {
        match self.resolved() {
            Some(Type::Var(v)) => v.root(),
            _ => self.clone(),
        }
    }

    pub fn set_resolved(&self, ty: Type) {
        *self.0.resolved.borrow_mut() = Some(ty);
    }

    pub fn bind(&self, ty: Type) {
        *self.0.resolved.borrow_mut() = if let Type::Var(ref v) = ty
            && v.resolved().is_some()
        {
            v.resolved()
        } else {
            Some(ty)
        }
    }
}

impl PartialEq for TypeVar {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for TypeVar {}

impl Hash for TypeVar {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (Rc::as_ptr(&self.0) as usize).hash(state);
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Type {
    Bool,
    Float,
    Int,
    Str,
    Unit,
    Arrow { param: Box<Self>, ret: Box<Self> },
    Action { ret: Box<Self> },
    List { elements: Box<Self> },
    Named(SymbolId, Vec<Self>),
    Var(TypeVar),
}

impl Type {
    pub fn fresh() -> Self {
        Self::Var(TypeVar::fresh())
    }

    pub fn curried(params: impl DoubleEndedIterator<Item = Self>, ret: Self) -> Self {
        params.rev().fold(ret, |ret, param| Self::Arrow {
            param: Box::new(param),
            ret: Box::new(ret),
        })
    }

    pub fn chase(&self) -> Self {
        match self {
            Self::Var(v) => v.resolved().map_or_else(
                || self.clone(),
                |inner| {
                    let final_type = inner.chase();
                    v.set_resolved(final_type.clone());
                    final_type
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
            Self::Named(sym, args) => Self::Named(sym, args.iter().map(Self::zonk).collect()),
            other => other,
        }
    }

    /// Basically `is_impure`
    pub fn contains_action(&self) -> bool {
        match self.zonk() {
            Self::Action { .. } => true,
            Self::Arrow { param, ret } => param.contains_action() || ret.contains_action(),
            Self::List { elements } => elements.contains_action(),
            Self::Named(_, args) => args.iter().any(Self::contains_action),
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
            Self::Named(sym, args) => {
                Self::Named(sym, args.iter().map(Self::erase_actions).collect())
            }
            other => other,
        }
    }

    pub fn unify(&self, with: &Self, loc: Loc, symbols: &Symbols) -> Result<()> {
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
                p1.unify(&p2, loc, symbols)?;
                r1.unify(&r2, loc, symbols)
            }
            (Self::Action { ret: r1 }, Self::Action { ret: r2 }) => r1.unify(&r2, loc, symbols),
            (Self::List { elements: e1 }, Self::List { elements: e2 }) => {
                e1.unify(&e2, loc, symbols)
            }
            (Self::Named(s1, a1), Self::Named(s2, a2)) if s1 == s2 && a1.len() == a2.len() => {
                for (arg1, arg2) in a1.iter().zip(&a2) {
                    arg1.unify(arg2, loc, symbols)?;
                }
                Ok(())
            }
            (t1, t2) => err!(
                ErrorKind::TypeMismatch,
                loc,
                format!(
                    "Mismatched types, expected {}, found {}",
                    t1.display(symbols),
                    t2.display(symbols)
                ),
            ),
        }
    }

    pub fn free_vars(&self, out: &mut HashSet<TypeVar>) {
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
            Self::Named(_, args) => {
                for arg in args {
                    arg.free_vars(out);
                }
            }
            _ => {}
        }
    }

    pub fn occurs(&self, v: &TypeVar) -> bool {
        match self {
            Self::Var(v2) => v == v2,
            Self::Arrow { param, ret } => param.occurs(v) || ret.occurs(v),
            Self::Action { ret } => ret.occurs(v),
            Self::List { elements } => elements.occurs(v),
            Self::Named(_, args) => args.iter().any(|arg| arg.occurs(v)),
            _ => false,
        }
    }

    pub fn substitute(&self, mapping: &HashMap<TypeVar, Self>) -> Self {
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
            Self::Named(sym, args) => Self::Named(
                *sym,
                args.iter().map(|arg| arg.substitute(mapping)).collect(),
            ),
            other => other.clone(),
        }
    }
}

impl From<&Lit> for Type {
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

impl Type {
    pub fn display<'a>(&'a self, symbols: &'a Symbols) -> impl Display + 'a {
        DisplayType { ty: self, symbols }
    }
}

struct DisplayType<'a> {
    ty: &'a Type,
    symbols: &'a Symbols,
}

impl Display for DisplayType<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        let symbols = self.symbols;
        match self.ty {
            Type::Int => write!(f, "Int"),
            Type::Bool => write!(f, "Bool"),
            Type::Str => write!(f, "Str"),
            Type::Float => write!(f, "Float"),
            Type::Unit => write!(f, "()"),
            Type::Arrow { param, ret } => match param.as_ref() {
                Type::Arrow { .. } => {
                    write!(
                        f,
                        "({}) -> {}",
                        param.display(symbols),
                        ret.display(symbols)
                    )
                }
                _ => write!(f, "{} -> {}", param.display(symbols), ret.display(symbols)),
            },
            Type::Action { ret } => write!(f, "Action<{}>", ret.display(symbols)),
            Type::List { elements } => write!(f, "List<{}>", elements.display(symbols)),
            Type::Named(sym, args) => {
                write!(f, "{}", symbols[*sym].node)?;
                for arg in args {
                    let needs_parens = matches!(arg, Type::Arrow { .. })
                        || matches!(arg, Type::Named(_, args) if !args.is_empty());
                    if needs_parens {
                        write!(f, " ({})", arg.display(symbols))?;
                    } else {
                        write!(f, " {}", arg.display(symbols))?;
                    }
                }
                Ok(())
            }
            Type::Var(_) => write!(f, "'t"),
        }
    }
}
