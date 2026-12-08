mod constraint;
mod exhaustiveness;
mod generic_signature;
mod infer_ctx;
mod print;
mod scheme;
mod type_env;
mod typed_clause;
mod typed_expr;
mod typed_stmt;

pub use constraint::Constraint;
pub use generic_signature::GenericSignature;
pub use infer_ctx::InferCtx;
pub use print::Pretty;
pub use scheme::Scheme;
pub use type_env::TypeEnv;
pub use typed_clause::TypedClause;
pub use typed_expr::{TypedExpr, TypedExprKind};
pub use typed_stmt::{TypedFunction, TypedStmt};

use crate::{
    diagnostics::{ErrorKind, Result, UnwrapOrIce as _, Warning, WarningKind},
    err,
    intrinsics::Intrinsic,
    model::{BinOp, Lit, Loc, Located, LocatedExt, Pat, Type, TypeDef, TypeDefs, TypeVar, UnaryOp},
    resolver::{
        ResolvedClause, ResolvedExpr, ResolvedFunction, ResolvedStmt, Signature, SymbolId, Symbols,
    },
};
use exhaustiveness::Ctor;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    mem::take,
    rc::Rc,
};

pub struct CheckResult {
    pub stmts: Result<Vec<Located<TypedStmt>>>,
    pub schemes: HashMap<SymbolId, Scheme>,
    pub warnings: Vec<Warning>,
}

pub fn check(
    stmts: Vec<Located<ResolvedStmt>>,
    exports: &HashMap<String, SymbolId>,
    symbols: &Symbols,
    intrinsics: &HashMap<Intrinsic, SymbolId>,
    schemes: &HashMap<SymbolId, Scheme>,
    type_defs: &mut TypeDefs,
) -> CheckResult {
    let ctx = InferCtx::new();
    let mut checker = Checker::new(TypeEnv::root(intrinsics, schemes), ctx, symbols, type_defs);
    checker.check(stmts, exports)
}

struct Checker<'a> {
    env: Rc<RefCell<TypeEnv>>,
    ctx: InferCtx,
    warnings: Vec<Warning>,
    symbols: &'a Symbols,
    type_defs: &'a mut TypeDefs,
}

impl<'a> Checker<'a> {
    fn new(
        env: Rc<RefCell<TypeEnv>>,
        ctx: InferCtx,
        symbols: &'a Symbols,
        type_defs: &'a mut TypeDefs,
    ) -> Self {
        Self {
            env,
            ctx,
            warnings: Vec::new(),
            symbols,
            type_defs,
        }
    }

    fn check(
        &mut self,
        stmts: Vec<Located<ResolvedStmt>>,
        exports: &HashMap<String, SymbolId>,
    ) -> CheckResult {
        CheckResult {
            stmts: (|| {
                self.hoist(&stmts);
                let stmts = stmts
                    .into_iter()
                    .map(|s| self.infer_stmt(s))
                    .collect::<Result<Vec<_>>>()?
                    .into_iter()
                    .flatten()
                    .collect();
                self.check_constraints()?;
                Ok(stmts)
            })(),
            schemes: exports
                .values()
                .copied()
                .filter_map(|sym| self.env.borrow().get(sym).map(|scheme| (sym, scheme)))
                .collect(),
            warnings: take(&mut self.warnings),
        }
    }

    fn hoist(&mut self, stmts: &[Located<ResolvedStmt>]) {
        for stmt in stmts {
            match &stmt.node {
                ResolvedStmt::Function(ResolvedFunction {
                    sym,
                    declared,
                    clauses,
                }) => {
                    let arity = clauses.first().map_or(0, |c| c.patterns.len());
                    let self_type = declared.as_ref().map_or_else(
                        || {
                            let param_types: Vec<Type> =
                                (0..arity).map(|_| Type::fresh()).collect();
                            let ret_type = Type::fresh();
                            param_types
                                .iter()
                                .rev()
                                .fold(ret_type, |acc, p| Type::Arrow {
                                    param: Box::new(p.clone()),
                                    ret: Box::new(acc),
                                })
                        },
                        |sig| self.instantiate(&Self::scheme_from_declaration(sig)),
                    );

                    self.env.borrow_mut().set_mono(*sym, self_type);
                }
                ResolvedStmt::Enum {
                    name,
                    params,
                    items,
                } => {
                    self.type_defs.insert(
                        *name,
                        TypeDef::Enum {
                            params: params.clone(),
                            variants: items.clone(),
                        },
                    );
                }
                ResolvedStmt::Struct {
                    name,
                    params,
                    fields,
                } => {
                    self.type_defs.insert(
                        *name,
                        TypeDef::Struct {
                            params: params.clone(),
                            fields: fields
                                .iter()
                                .map(|(field, ty)| (*field, ty.node.clone()))
                                .collect(),
                        },
                    );
                }
                ResolvedStmt::Expr(_) | ResolvedStmt::Impure(_) => {}
            }
        }
    }

    fn fresh_named(&self, owner: SymbolId) -> Type {
        let arity = self
            .type_defs
            .get(&owner)
            .map_or(0, |type_def| type_def.params().len());
        Type::Named(owner, (0..arity).map(|_| Type::fresh()).collect())
    }

    fn scheme_from_declaration(sig: &Located<Signature>) -> Scheme {
        let raw_type =
            sig.node
                .params
                .iter()
                .rev()
                .fold(sig.node.ret.node.clone(), |acc, param| Type::Arrow {
                    param: Box::new(param.node.clone()),
                    ret: Box::new(acc),
                });

        let mut vars = HashSet::new();
        raw_type.free_vars(&mut vars);

        Scheme {
            vars: vars.into_iter().collect(),
            constraints: Vec::new(),
            ty: raw_type,
        }
    }

    fn env_free_vars(env: &Rc<RefCell<TypeEnv>>, skip: SymbolId) -> HashSet<TypeVar> {
        let mut out = HashSet::new();
        for (sym, scheme) in &env.borrow().bindings {
            if *sym == skip {
                continue;
            }
            let mut vars = HashSet::new();
            scheme.ty.zonk().free_vars(&mut vars);
            for v in &scheme.vars {
                vars.remove(v);
            }
            out.extend(vars);
        }

        if let Some(parent) = &env.borrow().parent {
            out.extend(Self::env_free_vars(parent, skip));
        }
        out
    }

    fn generalize(&mut self, ty: &Type, skip: SymbolId) -> Scheme {
        let mut type_vars = HashSet::new();
        ty.free_vars(&mut type_vars);
        let env_vars = Self::env_free_vars(&self.env, skip);
        let vars: Vec<TypeVar> = type_vars.difference(&env_vars).cloned().collect();

        let (mine, rest) = take(&mut self.ctx.constraints).into_iter().partition(|c| {
            let v = match &c.node {
                Constraint::Addable(v) | Constraint::Numeric(v) | Constraint::Sized(v) => v,
            };
            matches!(Type::Var(v.clone()).zonk(), Type::Var(resolved) if vars.contains(&resolved))
        });
        self.ctx.constraints = rest;
        Scheme {
            vars,
            constraints: mine,
            ty: ty.zonk(),
        }
    }

    fn instantiate(&mut self, scheme: &Scheme) -> Type {
        let mapping: HashMap<TypeVar, Type> = scheme
            .vars
            .iter()
            .cloned()
            .map(|v| (v, Type::fresh()))
            .collect();
        for c in &scheme.constraints {
            let fresh = match &c.node {
                Constraint::Addable(v) | Constraint::Numeric(v) | Constraint::Sized(v) => {
                    match mapping.get(v) {
                        Some(Type::Var(fresh)) => fresh.clone(),
                        _ => continue,
                    }
                }
            };
            let new_c = match &c.node {
                Constraint::Addable(_) => Constraint::Addable(fresh),
                Constraint::Numeric(_) => Constraint::Numeric(fresh),
                Constraint::Sized(_) => Constraint::Sized(fresh),
            };
            self.ctx.constraints.push(new_c.at(c.loc));
        }
        scheme.ty.zonk().substitute(&mapping)
    }

    fn check_constraints(&mut self) -> Result<()> {
        for c in take(&mut self.ctx.constraints) {
            match c.node {
                Constraint::Addable(v) => match Type::Var(v).zonk() {
                    Type::Float | Type::Int | Type::Str => {}
                    Type::Var(_) => {
                        self.warnings.push(Warning::with_help(
                        WarningKind::UnusedGeneric,
                        c.loc,
                        "Ambiguous types for `+`, expected Float, Int, or Str, found an unresolved generic type",
                    ));
                    }
                    other => {
                        return err!(
                            ErrorKind::TypeMismatch,
                            c.loc,
                            format!(
                                "Incorrect types for `+`, expected Float, Int, or Str, found {}",
                                other.display(self.symbols)
                            )
                        );
                    }
                },
                Constraint::Numeric(v) => match Type::Var(v).zonk() {
                    Type::Int | Type::Float => {}
                    Type::Var(_) => self.warnings.push(Warning::with_help(
                        WarningKind::UnusedGeneric,
                        c.loc,
                        "Ambiguous numeric type, expected Float or Int, found an unresolved generic type",
                    )),
                    other => {
                        return err!(
                            ErrorKind::TypeMismatch,
                            c.loc,
                            format!(
                                "Incorrect types for numeric operator, expected Float or Int, found {}",
                                other.display(self.symbols)
                            )
                        );
                    }
                },
                Constraint::Sized(v) => match Type::Var(v).zonk() {
                    Type::Str | Type::List { .. } => {}
                    Type::Var(_) => self.warnings.push(Warning::with_help(
                        WarningKind::UnusedGeneric,
                        c.loc,
                        "Ambiguous type for `len`/`slice`, expected Str or List, found an unresolved generic type",
                    )),
                    other => {
                        return err!(
                            ErrorKind::TypeMismatch,
                            c.loc,
                            format!(
                                "Incorrect type for `len`/`slice`, expected Str or List, found {}",
                                other.display(self.symbols)
                            )
                        );
                    }
                },
            }
        }
        Ok(())
    }

    fn is_irrefutable(pattern: &Pat) -> bool {
        match pattern {
            Pat::Any | Pat::Param(_) => true,
            Pat::Group { patterns } => patterns.iter().any(|p| Self::is_irrefutable(&p.node)),
            _ => false,
        }
    }

    fn check_exhaustiveness(
        &self,
        definitions: &[TypedClause],
        param_types: &[Type],
        loc: Loc,
    ) -> Result<()> {
        let rows: Vec<Vec<Pat>> = definitions
            .iter()
            .map(|c| c.patterns.iter().map(|p| p.node.clone()).collect())
            .collect();

        if let Some(witness) = self.find_unmatched_matrix(&rows, param_types) {
            return err!(
                ErrorKind::NonExhaustiveMatch,
                loc,
                format!(
                    "Non-exhaustive patterns: missing case for {}",
                    witness.join(" ")
                )
            );
        }
        Ok(())
    }

    fn find_unmatched_matrix(&self, rows: &[Vec<Pat>], types: &[Type]) -> Option<Vec<String>> {
        if types.is_empty() {
            return if rows.is_empty() {
                Some(Vec::new())
            } else {
                None
            };
        }

        if rows.iter().any(|row| row.iter().all(Self::is_irrefutable)) {
            return None;
        }

        let rows = Self::expand_first_column(rows);
        let first_type = types[0].zonk();
        let rest_types = &types[1..];

        if rows.iter().all(|row| Self::is_irrefutable(&row[0])) {
            let default_rows: Vec<Vec<Pat>> = rows.iter().map(|row| row[1..].to_vec()).collect();
            return self
                .find_unmatched_matrix(&default_rows, rest_types)
                .map(|mut witness| {
                    witness.insert(0, "_".to_string());
                    witness
                });
        }

        match Ctor::of(&first_type, self.type_defs, self.symbols) {
            None => {
                let default_rows: Vec<Vec<Pat>> = rows
                    .iter()
                    .filter(|row| Self::is_irrefutable(&row[0]))
                    .map(|row| row[1..].to_vec())
                    .collect();

                self.find_unmatched_matrix(&default_rows, rest_types)
                    .map(|mut witness| {
                        witness.insert(0, "_".to_string());
                        witness
                    })
            }
            Some(ctors) => {
                for ctor in ctors {
                    let spec_rows: Vec<Vec<Pat>> = rows
                        .iter()
                        .filter_map(|row| {
                            Self::specialize_row(&row[0], &ctor).map(|mut fields| {
                                fields.extend(row[1..].iter().cloned());
                                fields
                            })
                        })
                        .collect();

                    let sub_types: Vec<Type> = ctor
                        .field_types(&first_type)
                        .into_iter()
                        .chain(rest_types.iter().cloned())
                        .collect();

                    if let Some(mut witness) = self.find_unmatched_matrix(&spec_rows, &sub_types) {
                        let rest_witness = witness.split_off(ctor.arity());
                        let mut result = vec![ctor.render(&witness)];
                        result.extend(rest_witness);
                        return Some(result);
                    }
                }
                None
            }
        }
    }

    fn expand_first_column(rows: &[Vec<Pat>]) -> Vec<Vec<Pat>> {
        let mut out = Vec::new();
        for row in rows {
            match &row[0] {
                Pat::Group { patterns } => {
                    for alt in patterns {
                        let mut new_row = row.clone();
                        new_row[0] = alt.node.clone();
                        out.push(new_row);
                    }
                }
                _ => out.push(row.clone()),
            }
        }
        out
    }

    fn specialize_row(pattern: &Pat, ctor: &Ctor) -> Option<Vec<Pat>> {
        match (pattern, ctor) {
            (Pat::Any | Pat::Param(_), _) => Some(vec![Pat::Any; ctor.arity()]),
            (Pat::Lit(Lit::Bool(true)), Ctor::True)
            | (Pat::Lit(Lit::Bool(false)), Ctor::False)
            | (Pat::EmptyList, Ctor::Empty) => Some(Vec::new()),
            (Pat::Cons { x, xs }, Ctor::Cons) => Some(vec![x.node.clone(), xs.node.clone()]),
            (Pat::Ctor { tag, .. }, Ctor::Variant { tag: ctor_tag, .. }) if tag == ctor_tag => {
                Some(Vec::new())
            }
            (Pat::Group { .. }, _) => {
                unreachable!("Group patterns are expanded before specialization")
            }
            _ => None,
        }
    }

    fn bind_pattern(
        &self,
        pattern: &Located<Pat>,
        ty: Type,
        bound: &mut HashMap<SymbolId, Type>,
        symbols: &Symbols,
    ) -> Result<()> {
        match &pattern.node {
            Pat::Any => Ok(()),
            Pat::EmptyList => {
                let list_type = Type::List {
                    elements: Box::new(Type::fresh()),
                };
                ty.unify(&list_type, pattern.loc, symbols)
            }
            Pat::Param(sym) => {
                bound.insert(*sym, ty);
                Ok(())
            }
            Pat::Lit(value) => ty.unify(&Type::from(value), pattern.loc, symbols),
            Pat::Cons { x, xs } => {
                let elem_type = Type::fresh();
                let list_type = Type::List {
                    elements: Box::new(elem_type.clone()),
                };
                ty.unify(&list_type, pattern.loc, symbols)?;
                self.bind_pattern(x, elem_type, bound, symbols)?;
                self.bind_pattern(xs, list_type, bound, symbols)
            }
            Pat::Ctor { owner, .. } => ty.unify(&self.fresh_named(*owner), pattern.loc, symbols),
            Pat::Group { patterns } => {
                let mut merged: HashMap<SymbolId, Type> = HashMap::new();
                for alt in patterns {
                    let mut alt_bound = HashMap::new();
                    self.bind_pattern(alt, ty.clone(), &mut alt_bound, symbols)?;
                    for (sym, t) in alt_bound {
                        match merged.get(&sym) {
                            Some(existing) => existing.unify(&t, pattern.loc, symbols)?,
                            None => {
                                merged.insert(sym, t);
                            }
                        }
                    }
                }
                bound.extend(merged);
                Ok(())
            }
        }
    }

    fn infer_expr(&mut self, expr: Located<ResolvedExpr>) -> Result<Located<TypedExpr>> {
        let (kind, ty) = match expr.node {
            ResolvedExpr::Lit(value) => {
                let ty = Type::from(&value);
                (TypedExprKind::Lit(value), ty)
            }
            ResolvedExpr::Ident(sym) => {
                let scheme = &self
                    .env
                    .borrow()
                    .get(sym)
                    .unwrap_or_ice_with(expr.loc, || format!("{sym:?} was never bound"));
                let bound = self.instantiate(scheme);
                let ty = self.verify_purity(bound, &self.symbols[sym].node, expr.loc)?;
                (TypedExprKind::Ident(sym), ty)
            }
            ResolvedExpr::Unary { op, expr } => {
                let expr = Box::new(self.infer_expr(*expr)?);

                let ty = match op.node {
                    UnaryOp::Not => {
                        expr.node.ty.unify(&Type::Bool, expr.loc, self.symbols)?;
                        Type::Bool
                    }
                    UnaryOp::Neg => match expr.node.ty.zonk() {
                        Type::Int => Type::Int,
                        Type::Float => Type::Float,
                        Type::Var(v) => {
                            self.ctx
                                .constraints
                                .push(Constraint::Numeric(v.clone()).at(op.loc));
                            Type::Var(v)
                        }
                        other => {
                            return err!(
                                ErrorKind::TypeMismatch,
                                expr.loc,
                                format!(
                                    "Incorrect type for `-`, expected Float or Int, found {}",
                                    other.display(self.symbols)
                                )
                            );
                        }
                    },
                };
                (TypedExprKind::Unary { op: op.node, expr }, ty)
            }
            ResolvedExpr::Binary { left, op, right } => {
                let left = Box::new(self.infer_expr(*left)?);
                let right = Box::new(self.infer_expr(*right)?);
                let left_type = left.node.ty.zonk();
                let right_type = right.node.ty.zonk();

                left_type.unify(&right_type, expr.loc, self.symbols)?;
                let left_type = left_type.zonk();

                let ty = match op.node {
                    BinOp::Add => match left_type {
                        Type::Float => Type::Float,
                        Type::Int => Type::Int,
                        Type::Str => Type::Str,
                        Type::Var(v) => {
                            self.ctx
                                .constraints
                                .push(Constraint::Addable(v.clone()).at(op.loc));
                            Type::Var(v)
                        }
                        _ => {
                            return err!(
                                ErrorKind::TypeMismatch,
                                left.loc,
                                format!(
                                    "Incorrect types for `{op}`, expected Float, Int, or Str, found {}",
                                    left_type.display(self.symbols)
                                )
                            );
                        }
                    },
                    BinOp::Sub | BinOp::Mul | BinOp::Div => match left_type {
                        Type::Int => Type::Int,
                        Type::Float => Type::Float,
                        Type::Var(v) => {
                            self.ctx
                                .constraints
                                .push(Constraint::Numeric(v.clone()).at(op.loc));
                            Type::Var(v)
                        }
                        _ => {
                            return err!(
                                ErrorKind::TypeMismatch,
                                left.loc,
                                format!(
                                    "Incorrect types for `{op}`, expected Float or Int, found {}",
                                    left_type.display(self.symbols)
                                )
                            );
                        }
                    },
                    BinOp::Pow | BinOp::Mod => {
                        match left_type.unify(&Type::Int, left.loc, self.symbols) {
                            Ok(a) => a,
                            Err(e) if e.kind == ErrorKind::TypeMismatch => {
                                return err!(
                                    ErrorKind::TypeMismatch,
                                    op.loc,
                                    format!(
                                        "Incorrect types for `{op}`, expected Int, found {}",
                                        left_type.display(self.symbols)
                                    )
                                );
                            }
                            Err(e) => return Err(e),
                        }
                        Type::Int
                    }
                    BinOp::And | BinOp::Or | BinOp::Xor => match left_type {
                        Type::Bool => Type::Bool,
                        Type::Int => Type::Int,
                        _ => {
                            return err!(
                                ErrorKind::TypeMismatch,
                                left.loc,
                                format!(
                                    "Incorrect types for `{op}`, expected Bool or Int, found {}",
                                    left_type.display(self.symbols)
                                )
                            );
                        }
                    },
                    BinOp::Eq | BinOp::Ne => Type::Bool,
                    BinOp::Gt | BinOp::Ge | BinOp::Lt | BinOp::Le => match left_type {
                        Type::Float | Type::Int => Type::Bool,
                        Type::Var(v) => {
                            self.ctx.constraints.push(Constraint::Numeric(v).at(op.loc));
                            Type::Bool
                        }
                        _ => {
                            return err!(
                                ErrorKind::TypeMismatch,
                                left.loc,
                                format!(
                                    "Incorrect types for `{op}`, expected Float or Int, found {}",
                                    left_type.display(self.symbols)
                                )
                            );
                        }
                    },
                };

                (
                    TypedExprKind::Binary {
                        left,
                        op: op.node,
                        right,
                    },
                    ty,
                )
            }
            ResolvedExpr::Call { function, arg } => {
                let function = Box::new(self.infer_expr(*function)?);
                let arg = Box::new(self.infer_expr(*arg)?);
                let ret_type = Type::fresh();
                function.node.ty.unify(
                    &Type::Arrow {
                        param: Box::new(arg.node.ty.clone()),
                        ret: Box::new(ret_type.clone()),
                    },
                    function.loc,
                    self.symbols,
                )?;
                let ty = ret_type.zonk();
                (TypedExprKind::Call { function, arg }, ty)
            }
            ResolvedExpr::If {
                branches,
                otherwise,
            } => {
                let otherwise = Box::new(self.infer_expr(*otherwise)?);
                let result_type = otherwise.node.ty.clone();
                let mut typed_branches = Vec::with_capacity(branches.len());
                for (condition, body) in branches {
                    let condition = self.infer_expr(condition)?;
                    condition
                        .node
                        .ty
                        .unify(&Type::Bool, condition.loc, self.symbols)?;
                    let body = self.infer_expr(body)?;
                    body.node.ty.unify(&result_type, body.loc, self.symbols)?;
                    typed_branches.push((condition, body));
                }

                let ty = result_type.zonk();
                (
                    TypedExprKind::If {
                        branches: typed_branches,
                        otherwise,
                    },
                    ty,
                )
            }
            ResolvedExpr::Lambda { pattern, body } => {
                let parent_env = self.env.clone();

                let param_type = Type::fresh();

                self.env = TypeEnv::child_of(parent_env.clone());
                let mut bound = HashMap::new();
                self.bind_pattern(&pattern, param_type.clone(), &mut bound, self.symbols)?;
                for (name, ty) in bound {
                    self.env.borrow_mut().set_mono(name, ty);
                }

                let body = Box::new(self.infer_expr(*body)?);
                self.env = parent_env;

                let ty = Type::Arrow {
                    param: Box::new(param_type.zonk()),
                    ret: Box::new(body.node.ty.clone()),
                };

                (TypedExprKind::Lambda { pattern, body }, ty)
            }
            ResolvedExpr::List { elements } => {
                let mut elements = elements.into_iter();
                match elements.next() {
                    None => (
                        TypedExprKind::List {
                            elements: Vec::new(),
                        },
                        Type::List {
                            elements: Box::new(Type::fresh()),
                        },
                    ),
                    Some(first) => {
                        let first = self.infer_expr(first)?;
                        let first_type = first.node.ty.zonk();

                        let rest = elements
                            .map(|e| {
                                let e = self.infer_expr(e)?;
                                let e_type = e.node.ty.zonk();
                                first_type.unify(&e_type, expr.loc, self.symbols)?;
                                Ok(e)
                            })
                            .collect::<Result<Vec<_>>>()?;

                        (
                            TypedExprKind::List {
                                elements: std::iter::once(first).chain(rest).collect(),
                            },
                            Type::List {
                                elements: Box::new(first_type),
                            },
                        )
                    }
                }
            }
            ResolvedExpr::StructLit { owner, fields } => {
                let (params, declared) = match self.type_defs.get(&owner) {
                    Some(TypeDef::Struct { params, fields }) => (params.clone(), fields.clone()),
                    _ => {
                        return err!(
                            ErrorKind::UnsupportedExpr,
                            expr.loc,
                            format!("`{}` is not a struct", self.symbols[owner].node)
                        );
                    }
                };
                let mapping: HashMap<TypeVar, Type> = params
                    .iter()
                    .map(|param| (param.clone(), Type::fresh()))
                    .collect();

                let mut provided: HashMap<String, Located<ResolvedExpr>> =
                    HashMap::with_capacity(fields.len());
                for (name, value) in fields {
                    if !declared
                        .iter()
                        .any(|(field, _)| self.symbols[*field].node == name.node)
                    {
                        return err!(
                            ErrorKind::InvalidIdentifier,
                            name.loc,
                            format!(
                                "Struct `{}` has no field `{}`",
                                self.symbols[owner].node, name.node
                            )
                        );
                    }
                    if provided.insert(name.node.clone(), value).is_some() {
                        return err!(
                            ErrorKind::DuplicateName,
                            name.loc,
                            format!("Field `{}` is specified more than once", name.node)
                        );
                    }
                }

                let mut typed = Vec::with_capacity(declared.len());
                for (field, field_type) in &declared {
                    let field_name = self.symbols[*field].node.clone();
                    let Some(value) = provided.remove(&field_name) else {
                        return err!(
                            ErrorKind::InvalidArguments,
                            expr.loc,
                            format!(
                                "Missing field `{field_name}` in `{}`",
                                self.symbols[owner].node
                            )
                        );
                    };
                    let value = self.infer_expr(value)?;
                    value.node.ty.unify(
                        &field_type.substitute(&mapping),
                        value.loc,
                        self.symbols,
                    )?;
                    typed.push(value);
                }

                (
                    TypedExprKind::StructLit { fields: typed },
                    Type::Named(
                        owner,
                        params.iter().map(|param| mapping[param].clone()).collect(),
                    ),
                )
            }
            ResolvedExpr::Ctor { owner, tag, .. } => {
                (TypedExprKind::Ctor { tag }, self.fresh_named(owner))
            }
            ResolvedExpr::Field { object, field } => {
                let object = Box::new(self.infer_expr(*object)?);
                let (owner, type_args) = match object.node.ty.zonk() {
                    Type::Named(owner, args) => (owner, args),
                    other => {
                        return err!(
                            ErrorKind::TypeMismatch,
                            object.loc,
                            format!(
                                "Cannot access field `{}` on a value of type {}",
                                field.node,
                                other.display(self.symbols)
                            )
                        );
                    }
                };
                let (params, declared) = match self.type_defs.get(&owner) {
                    Some(TypeDef::Struct { params, fields }) => (params.clone(), fields.clone()),
                    _ => {
                        return err!(
                            ErrorKind::UnsupportedExpr,
                            field.loc,
                            format!(
                                "Cannot access field `{}` on enum `{}`",
                                field.node, self.symbols[owner].node
                            )
                        );
                    }
                };
                let mapping: HashMap<TypeVar, Type> = params.into_iter().zip(type_args).collect();
                let Some((index, field_type)) =
                    declared.iter().enumerate().find_map(|(index, (sym, ty))| {
                        (self.symbols[*sym].node == field.node)
                            .then(|| (index, ty.substitute(&mapping)))
                    })
                else {
                    return err!(
                        ErrorKind::InvalidIdentifier,
                        field.loc,
                        format!(
                            "Struct `{}` has no field `{}`",
                            self.symbols[owner].node, field.node
                        )
                    );
                };
                (TypedExprKind::Field { object, index }, field_type)
            }
            ResolvedExpr::Block { stmts, result } => {
                let parent_env = self.env.clone();
                self.env = TypeEnv::child_of(parent_env.clone());
                let stmts = self.infer_block(stmts)?;
                let result = Box::new(self.infer_expr(*result)?);
                self.env = parent_env;
                let ty = result.node.ty.zonk();
                (TypedExprKind::Block { stmts, result }, ty)
            }
        };
        Ok(TypedExpr::new(kind, ty).at(expr.loc))
    }

    fn infer_stmt(&mut self, stmt: Located<ResolvedStmt>) -> Result<Option<Located<TypedStmt>>> {
        let loc = stmt.loc;
        let typed = match stmt.node {
            ResolvedStmt::Function(ResolvedFunction {
                sym,
                declared,
                clauses,
            }) => {
                let arity = clauses.first().map_or(0, |c| c.patterns.len());
                let hoisted = self
                    .env
                    .borrow()
                    .get(sym)
                    .unwrap_or_ice_with(loc, || format!("`{sym:?}` was not hoisted"));
                let self_type = self.instantiate(&hoisted);

                let mut ret_type = self_type.clone();
                let mut param_types = Vec::with_capacity(arity);
                for _ in 0..arity {
                    match ret_type {
                        Type::Arrow { param, ret } => {
                            param_types.push(*param);
                            ret_type = *ret;
                        }
                        _ => {
                            return err!(
                                ErrorKind::TypeMismatch,
                                loc,
                                "Function declaration has fewer parameters than the definition"
                            );
                        }
                    }
                }

                let parent_env = self.env.clone();
                self.env = TypeEnv::child_of(parent_env.clone());

                let mut typed_clauses = Vec::with_capacity(clauses.len());
                for clause in clauses {
                    let ResolvedClause { patterns, body } = clause;
                    let fn_env = self.env.clone();
                    self.env = TypeEnv::child_of(fn_env.clone());
                    for (pat, param_type) in patterns.iter().zip(&param_types) {
                        let mut bound = HashMap::new();
                        self.bind_pattern(pat, param_type.clone(), &mut bound, self.symbols)?;
                        for (name, ty) in bound {
                            self.env.borrow_mut().set_mono(name, ty);
                        }
                    }

                    let body = self.infer_expr(body)?;
                    body.node.ty.unify(&ret_type, body.loc, self.symbols)?;

                    self.env = fn_env;
                    typed_clauses.push(TypedClause { patterns, body });
                }

                self.check_exhaustiveness(&typed_clauses, &param_types, loc)?;
                let ty = self_type.zonk();
                self.forbid_unit_return(&ty, loc)?;

                self.env = parent_env;

                let scheme = declared
                    .as_ref()
                    .map_or_else(|| self.generalize(&ty, sym), Self::scheme_from_declaration);
                self.env.borrow_mut().set(sym, scheme);

                TypedStmt::Function(TypedFunction {
                    sym,
                    clauses: typed_clauses,
                    ty,
                })
            }
            ResolvedStmt::Expr(expr) => TypedStmt::Expr(self.infer_expr(expr.at(stmt.loc))?.node),
            ResolvedStmt::Impure(stmts) => {
                let parent_env = self.env.clone();
                let was_pure = self.ctx.pure;
                self.env = TypeEnv::child_of(parent_env.clone());
                self.ctx.pure = false;
                let stmts_result = self.infer_block(stmts);
                self.env = parent_env;
                self.ctx.pure = was_pure;
                TypedStmt::Block(stmts_result?)
            }
            ResolvedStmt::Enum { .. } | ResolvedStmt::Struct { .. } => return Ok(None),
        }
        .at(loc);
        Ok(Some(typed))
    }

    fn infer_block(
        &mut self,
        stmts: Vec<Located<ResolvedStmt>>,
    ) -> Result<Vec<Located<TypedStmt>>> {
        self.hoist(&stmts);
        Ok(stmts
            .into_iter()
            .map(|s| self.infer_stmt(s))
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .flatten()
            .collect())
    }

    /// Verifies that actions are only used inside impure environments and erases the `Action` marker.
    fn verify_purity(&self, ty: Type, name: &str, loc: Loc) -> Result<Type> {
        if !ty.contains_action() {
            return Ok(ty);
        }

        if self.ctx.pure {
            return err!(
                ErrorKind::DisallowedImpureCall,
                loc,
                format!("Cannot use the action `{name}` outside an impure block")
            );
        }

        Ok(ty.erase_actions())
    }

    /// Pure functions are not allowed to return `Unit`.
    ///
    /// A `Unit` return means no output, but pure functions must always output something.
    fn forbid_unit_return(&self, ty: &Type, loc: Loc) -> Result<()> {
        if !self.ctx.pure {
            return Ok(());
        }

        let mut ret = ty.clone();
        while let Type::Arrow { ret: inner, .. } = ret.chase() {
            ret = *inner;
        }

        if ret.chase() == Type::Unit {
            return err!(
                ErrorKind::UnitReturn,
                loc,
                "Pure functions cannot return `Unit`"
            );
        }

        Ok(())
    }
}
