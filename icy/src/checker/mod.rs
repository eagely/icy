mod constraint;
mod exhaustiveness;
mod generic_signature;
mod infer_ctx;
mod print;
mod scheme;
mod ty_env;
mod typed_clause;
mod typed_expr;
mod typed_stmt;

pub use constraint::Constraint;
pub use generic_signature::GenericSignature;
pub use infer_ctx::InferCtx;
pub use print::Pretty;
pub use scheme::Scheme;
pub use ty_env::TyEnv;
pub use typed_clause::TypedClause;
pub use typed_expr::{TypedExpr, TypedExprKind};
pub use typed_stmt::{TypedFunction, TypedStmt};

use crate::{
    diagnostics::{ErrorKind, Result, UnwrapOrIce as _, Warning, WarningKind},
    err, error,
    model::{BinOp, Lit, Loc, Located, LocatedExt, Pat, Ty, TyVar, UnaryOp},
    resolver::{
        Resolved, ResolvedClause, ResolvedExpr, ResolvedFunction, ResolvedStmt, Signature, SymbolId,
    },
};
use exhaustiveness::Ctor;
use oxc_index::IndexVec;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    mem::take,
    path::PathBuf,
    rc::Rc,
};

pub struct CheckResult {
    pub stmts: Result<Vec<Located<TypedStmt>>>,
    pub exports: HashMap<String, Scheme>,
    pub warnings: Vec<Warning>,
}

pub fn check(
    resolved: Resolved,
    symbols: &IndexVec<SymbolId, Located<String>>,
    deps: HashMap<PathBuf, Rc<HashMap<String, Scheme>>>,
) -> CheckResult {
    let Resolved {
        private_symbols,
        ast,
        builtins,
    } = resolved;
    let ctx = InferCtx::new();
    let mut checker = Checker::new(TyEnv::root(&builtins), ctx, deps, symbols);
    checker.check(ast, symbols, &private_symbols)
}

struct Checker<'a> {
    env: Rc<RefCell<TyEnv>>,
    ctx: InferCtx,
    deps: HashMap<PathBuf, Rc<HashMap<String, Scheme>>>,
    warnings: Vec<Warning>,
    symbols: &'a IndexVec<SymbolId, Located<String>>,
}

impl<'a> Checker<'a> {
    const fn new(
        env: Rc<RefCell<TyEnv>>,
        ctx: InferCtx,
        deps: HashMap<PathBuf, Rc<HashMap<String, Scheme>>>,
        symbols: &'a IndexVec<SymbolId, Located<String>>,
    ) -> Self {
        Self {
            env,
            ctx,
            deps,
            warnings: Vec::new(),
            symbols,
        }
    }

    fn check(
        &mut self,
        stmts: Vec<Located<ResolvedStmt>>,
        symbols: &IndexVec<SymbolId, Located<String>>,
        private: &HashSet<String>,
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
            exports: self.build_exports(symbols, private),
            warnings: take(&mut self.warnings),
        }
    }

    fn build_exports(
        &self,
        symbols: &IndexVec<SymbolId, Located<String>>,
        private: &HashSet<String>,
    ) -> HashMap<String, Scheme> {
        take(&mut self.env.borrow_mut().bindings)
            .into_iter()
            .filter_map(|(sym, scheme)| {
                let name = &symbols[sym].node;
                (!private.contains(name)).then(|| (name.clone(), scheme))
            })
            .collect()
    }

    fn hoist(&mut self, stmts: &[Located<ResolvedStmt>]) {
        for stmt in stmts {
            if let ResolvedStmt::Function(ResolvedFunction {
                sym,
                declared,
                clauses,
            }) = &stmt.node
            {
                let arity = clauses.first().map_or(0, |c| c.patterns.len());
                let self_ty = declared.as_ref().map_or_else(
                    || {
                        let param_tys: Vec<Ty> = (0..arity).map(|_| Ty::fresh()).collect();
                        let ret_ty = Ty::fresh();
                        param_tys.iter().rev().fold(ret_ty, |acc, p| Ty::Arrow {
                            param: Box::new(p.clone()),
                            ret: Box::new(acc),
                        })
                    },
                    |sig| self.instantiate(&Self::scheme_from_declaration(sig)),
                );

                self.env.borrow_mut().set_mono(*sym, self_ty);
            }
        }
    }

    fn scheme_from_declaration(sig: &Located<Signature>) -> Scheme {
        let raw_ty = sig
            .node
            .params
            .iter()
            .rev()
            .fold(sig.node.ret.node.clone(), |acc, param| Ty::Arrow {
                param: Box::new(param.node.clone()),
                ret: Box::new(acc),
            });

        let mut vars = HashSet::new();
        raw_ty.free_vars(&mut vars);

        Scheme {
            vars: vars.into_iter().collect(),
            constraints: Vec::new(),
            ty: raw_ty,
        }
    }

    fn env_free_vars(env: &Rc<RefCell<TyEnv>>, skip: SymbolId) -> HashSet<TyVar> {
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

    fn generalize(&mut self, ty: &Ty, skip: SymbolId) -> Scheme {
        let mut ty_vars = HashSet::new();
        ty.free_vars(&mut ty_vars);
        let env_vars = Self::env_free_vars(&self.env, skip);
        let vars: Vec<TyVar> = ty_vars.difference(&env_vars).cloned().collect();

        let (mine, rest) = take(&mut self.ctx.constraints).into_iter().partition(|c| {
            let v = match &c.node {
                Constraint::Addable(v) | Constraint::Numeric(v) => v,
            };
            matches!(Ty::Var(v.clone()).zonk(), Ty::Var(resolved) if vars.contains(&resolved))
        });
        self.ctx.constraints = rest;
        Scheme {
            vars,
            constraints: mine,
            ty: ty.zonk(),
        }
    }

    fn instantiate(&mut self, scheme: &Scheme) -> Ty {
        let mapping: HashMap<TyVar, Ty> = scheme
            .vars
            .iter()
            .cloned()
            .map(|v| (v, Ty::fresh()))
            .collect();
        for c in &scheme.constraints {
            let fresh = match &c.node {
                Constraint::Addable(v) | Constraint::Numeric(v) => match mapping.get(v) {
                    Some(Ty::Var(fresh)) => fresh.clone(),
                    _ => continue,
                },
            };
            let new_c = match &c.node {
                Constraint::Addable(_) => Constraint::Addable(fresh),
                Constraint::Numeric(_) => Constraint::Numeric(fresh),
            };
            self.ctx.constraints.push(new_c.at(c.loc));
        }
        scheme.ty.zonk().substitute(&mapping)
    }

    fn check_constraints(&mut self) -> Result<()> {
        for c in take(&mut self.ctx.constraints) {
            match c.node {
                Constraint::Addable(v) => match Ty::Var(v).zonk() {
                    Ty::Float | Ty::Int | Ty::Str => {}
                    Ty::Var(_) => {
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
                                "Incorrect types for `+`, expected Float, Int, or Str, found {other}"
                            )
                        );
                    }
                },
                Constraint::Numeric(v) => match Ty::Var(v).zonk() {
                    Ty::Int | Ty::Float => {}
                    Ty::Var(_) => self.warnings.push(Warning::with_help(
                        WarningKind::UnusedGeneric,
                        c.loc,
                        "Ambiguous numeric type, expected Float or Int, found an unresolved generic type",
                    )),
                    other => {
                        return err!(
                            ErrorKind::TypeMismatch,
                            c.loc,
                            format!(
                                "Incorrect types for numeric operator, expected Float or Int, found {other}"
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

    fn check_exhaustiveness(definitions: &[TypedClause], param_tys: &[Ty], loc: Loc) -> Result<()> {
        let rows: Vec<Vec<Pat>> = definitions
            .iter()
            .map(|c| c.patterns.iter().map(|p| p.node.clone()).collect())
            .collect();

        if let Some(witness) = Self::find_unmatched_matrix(&rows, param_tys) {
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

    fn find_unmatched_matrix(rows: &[Vec<Pat>], tys: &[Ty]) -> Option<Vec<String>> {
        if tys.is_empty() {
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
        let first_ty = tys[0].zonk();
        let rest_tys = &tys[1..];

        match Ctor::of(&first_ty) {
            None => {
                let default_rows: Vec<Vec<Pat>> = rows
                    .iter()
                    .filter(|row| Self::is_irrefutable(&row[0]))
                    .map(|row| row[1..].to_vec())
                    .collect();

                Self::find_unmatched_matrix(&default_rows, rest_tys).map(|mut witness| {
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

                    let sub_tys: Vec<Ty> = ctor
                        .field_tys(&first_ty)
                        .into_iter()
                        .chain(rest_tys.iter().cloned())
                        .collect();

                    if let Some(mut witness) = Self::find_unmatched_matrix(&spec_rows, &sub_tys) {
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
            (Pat::Group { .. }, _) => {
                unreachable!("Group patterns are expanded before specialization")
            }
            _ => None,
        }
    }

    fn bind_pattern(
        pattern: &Located<Pat>,
        ty: Ty,
        bound: &mut HashMap<SymbolId, Ty>,
    ) -> Result<()> {
        match &pattern.node {
            Pat::Any => Ok(()),
            Pat::EmptyList => {
                let list_ty = Ty::List {
                    elements: Box::new(Ty::fresh()),
                };
                ty.unify(&list_ty, pattern.loc)
            }
            Pat::Param(sym) => {
                bound.insert(*sym, ty);
                Ok(())
            }
            Pat::Lit(value) => ty.unify(&Ty::from(value), pattern.loc),
            Pat::Cons { x, xs } => {
                let elem_ty = Ty::fresh();
                let list_ty = Ty::List {
                    elements: Box::new(elem_ty.clone()),
                };
                ty.unify(&list_ty, pattern.loc)?;
                Self::bind_pattern(x, elem_ty, bound)?;
                Self::bind_pattern(xs, list_ty, bound)
            }
            Pat::Group { patterns } => {
                let mut merged: HashMap<SymbolId, Ty> = HashMap::new();
                for alt in patterns {
                    let mut alt_bound = HashMap::new();
                    Self::bind_pattern(alt, ty.clone(), &mut alt_bound)?;
                    for (sym, t) in alt_bound {
                        match merged.get(&sym) {
                            Some(existing) => existing.unify(&t, pattern.loc)?,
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
                let ty = Ty::from(&value);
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
                        expr.node.ty.unify(&Ty::Bool, expr.loc)?;
                        Ty::Bool
                    }
                    UnaryOp::Neg => match expr.node.ty.zonk() {
                        Ty::Int => Ty::Int,
                        Ty::Float => Ty::Float,
                        Ty::Var(v) => {
                            self.ctx
                                .constraints
                                .push(Constraint::Numeric(v.clone()).at(op.loc));
                            Ty::Var(v)
                        }
                        other => {
                            return err!(
                                ErrorKind::TypeMismatch,
                                expr.loc,
                                format!(
                                    "Incorrect type for `-`, expected Float or Int, found {other}"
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
                let left_ty = left.node.ty.zonk();
                let right_ty = right.node.ty.zonk();

                left_ty.unify(&right_ty, expr.loc)?;
                let left_ty = left_ty.zonk();

                let ty = match op.node {
                    BinOp::Add => match left_ty {
                        Ty::Float => Ty::Float,
                        Ty::Int => Ty::Int,
                        Ty::Str => Ty::Str,
                        Ty::Var(v) => {
                            self.ctx
                                .constraints
                                .push(Constraint::Addable(v.clone()).at(op.loc));
                            Ty::Var(v)
                        }
                        _ => {
                            return err!(
                                ErrorKind::TypeMismatch,
                                left.loc,
                                format!(
                                    "Incorrect types for `{op}`, expected Float, Int, or Str, found {left_ty}"
                                )
                            );
                        }
                    },
                    BinOp::Sub | BinOp::Mul | BinOp::Div => match left_ty {
                        Ty::Int => Ty::Int,
                        Ty::Float => Ty::Float,
                        Ty::Var(v) => {
                            self.ctx
                                .constraints
                                .push(Constraint::Numeric(v.clone()).at(op.loc));
                            Ty::Var(v)
                        }
                        _ => {
                            return err!(
                                ErrorKind::TypeMismatch,
                                left.loc,
                                format!(
                                    "Incorrect types for `{op}`, expected Float or Int, found {left_ty}"
                                )
                            );
                        }
                    },
                    BinOp::Pow | BinOp::Mod => {
                        match left_ty.unify(&Ty::Int, left.loc) {
                            Ok(a) => a,
                            Err(e) if e.kind == ErrorKind::TypeMismatch => {
                                return err!(
                                    ErrorKind::TypeMismatch,
                                    op.loc,
                                    format!(
                                        "Incorrect types for `{op}`, expected Int, found {left_ty}",
                                    )
                                );
                            }
                            Err(e) => return Err(e),
                        }
                        Ty::Int
                    }
                    BinOp::And | BinOp::Or | BinOp::Xor => match left_ty {
                        Ty::Bool => Ty::Bool,
                        Ty::Int => Ty::Int,
                        _ => {
                            return err!(
                                ErrorKind::TypeMismatch,
                                left.loc,
                                format!(
                                    "Incorrect types for `{op}`, expected Bool or Int, found {left_ty}"
                                )
                            );
                        }
                    },
                    BinOp::Eq | BinOp::Ne => Ty::Bool,
                    BinOp::Gt | BinOp::Ge | BinOp::Lt | BinOp::Le => match left_ty {
                        Ty::Float | Ty::Int => Ty::Bool,
                        Ty::Var(v) => {
                            self.ctx.constraints.push(Constraint::Numeric(v).at(op.loc));
                            Ty::Bool
                        }
                        _ => {
                            return err!(
                                ErrorKind::TypeMismatch,
                                left.loc,
                                format!(
                                    "Incorrect types for `{op}`, expected Float or Int, found {left_ty}"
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
                let ret_ty = Ty::fresh();
                function.node.ty.unify(
                    &Ty::Arrow {
                        param: Box::new(arg.node.ty.clone()),
                        ret: Box::new(ret_ty.clone()),
                    },
                    function.loc,
                )?;
                let ty = ret_ty.zonk();
                (TypedExprKind::Call { function, arg }, ty)
            }
            ResolvedExpr::If {
                branches,
                otherwise,
            } => {
                let otherwise = Box::new(self.infer_expr(*otherwise)?);
                let result_ty = otherwise.node.ty.clone();
                let mut typed_branches = Vec::with_capacity(branches.len());
                for (condition, body) in branches {
                    let condition = self.infer_expr(condition)?;
                    condition.node.ty.unify(&Ty::Bool, condition.loc)?;
                    let body = self.infer_expr(body)?;
                    body.node.ty.unify(&result_ty, body.loc)?;
                    typed_branches.push((condition, body));
                }

                let ty = result_ty.zonk();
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

                let param_ty = Ty::fresh();

                self.env = TyEnv::child_of(parent_env.clone());
                let mut bound = HashMap::new();
                Self::bind_pattern(&pattern, param_ty.clone(), &mut bound)?;
                for (name, ty) in bound {
                    self.env.borrow_mut().set_mono(name, ty);
                }

                let body = Box::new(self.infer_expr(*body)?);
                self.env = parent_env;

                let ty = Ty::Arrow {
                    param: Box::new(param_ty.zonk()),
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
                        Ty::List {
                            elements: Box::new(Ty::fresh()),
                        },
                    ),
                    Some(first) => {
                        let first = self.infer_expr(first)?;
                        let first_ty = first.node.ty.zonk();

                        let rest = elements
                            .map(|e| {
                                let e = self.infer_expr(e)?;
                                let e_ty = e.node.ty.zonk();
                                first_ty.unify(&e_ty, expr.loc)?;
                                Ok(e)
                            })
                            .collect::<Result<Vec<_>>>()?;

                        (
                            TypedExprKind::List {
                                elements: std::iter::once(first).chain(rest).collect(),
                            },
                            Ty::List {
                                elements: Box::new(first_ty),
                            },
                        )
                    }
                }
            }
            ResolvedExpr::Block { stmts, result } => {
                let parent_env = self.env.clone();
                self.env = TyEnv::child_of(parent_env.clone());
                let stmts = self.infer_block(stmts)?;
                let result = Box::new(self.infer_expr(*result)?);
                self.env = parent_env;
                let ty = result.node.ty.zonk();
                (TypedExprKind::Block { stmts, result }, ty)
            }
            ResolvedExpr::Path { module, item } => {
                let exports = self
                    .deps
                    .get(&module)
                    .cloned()
                    .unwrap_or_ice_with(expr.loc, || {
                        format!("module {module:?} not found in deps")
                    });
                let scheme = exports.get(&item.node).ok_or_else(|| {
                    error!(
                        ErrorKind::ModuleNotFound,
                        item.loc,
                        format!("No `{}` exported from module {module:?}", item.node)
                    )
                })?;
                let bound = self.instantiate(scheme);
                let ty = self.verify_purity(bound, &item.node, expr.loc)?;
                (TypedExprKind::Path { module, item }, ty)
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
                let self_ty = self.instantiate(&hoisted);

                let mut ret_ty = self_ty.clone();
                let mut param_tys = Vec::with_capacity(arity);
                for _ in 0..arity {
                    match ret_ty {
                        Ty::Arrow { param, ret } => {
                            param_tys.push(*param);
                            ret_ty = *ret;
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
                self.env = TyEnv::child_of(parent_env.clone());

                let mut typed_clauses = Vec::with_capacity(clauses.len());
                for clause in clauses {
                    let ResolvedClause { patterns, body } = clause;
                    let fn_env = self.env.clone();
                    self.env = TyEnv::child_of(fn_env.clone());
                    for (pat, param_ty) in patterns.iter().zip(&param_tys) {
                        let mut bound = HashMap::new();
                        Self::bind_pattern(pat, param_ty.clone(), &mut bound)?;
                        for (name, ty) in bound {
                            self.env.borrow_mut().set_mono(name, ty);
                        }
                    }

                    let body = self.infer_expr(body)?;
                    body.node.ty.unify(&ret_ty, body.loc)?;

                    self.env = fn_env;
                    typed_clauses.push(TypedClause { patterns, body });
                }

                Self::check_exhaustiveness(&typed_clauses, &param_tys, loc)?;
                let ty = self_ty.zonk();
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
                self.env = TyEnv::child_of(parent_env.clone());
                self.ctx.pure = false;
                let stmts_result = self.infer_block(stmts);
                self.env = parent_env;
                self.ctx.pure = was_pure;
                TypedStmt::Block(stmts_result?)
            }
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
    fn verify_purity(&self, ty: Ty, name: &str, loc: Loc) -> Result<Ty> {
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
    fn forbid_unit_return(&self, ty: &Ty, loc: Loc) -> Result<()> {
        if !self.ctx.pure {
            return Ok(());
        }

        let mut ret = ty.clone();
        while let Ty::Arrow { ret: inner, .. } = ret.chase() {
            ret = *inner;
        }

        if ret.chase() == Ty::Unit {
            return err!(
                ErrorKind::UnitReturn,
                loc,
                "Pure functions cannot return `Unit`"
            );
        }

        Ok(())
    }
}
