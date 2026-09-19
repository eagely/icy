pub mod constraint;
pub mod infer_ctx;
pub mod scheme;
pub mod ty_env;

pub use constraint::Constraint;
pub use infer_ctx::InferCtx;
pub use scheme::Scheme;
pub use ty_env::TyEnv;

mod exhaustiveness;

use crate::{
    checker::exhaustiveness::Ctor::{self},
    diagnostics::{ErrorKind, Result, UnwrapOrIce as _, Warning, WarningKind},
    err, error,
    model::{
        Clause,
        Expr::{self},
        Lit, Loc, Located, LocatedExt, Pat, Stmt, Ty, TyVar, TypedClause, TypedExpr,
        TypedExprKind::{self},
        UnaryOp,
        ops::BinOp,
        typed_stmt::{TypedFunction, TypedStmt},
    },
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    mem::take,
    path::Path,
    rc::Rc,
};

pub struct CheckResult {
    pub stmts: Result<Vec<Located<TypedStmt>>>,
    pub exports: HashMap<String, Scheme>,
    pub warnings: Vec<Warning>,
}

pub fn check(
    stmts: Vec<Located<Stmt>>,
    ty_deps: HashMap<Rc<Path>, Rc<HashMap<String, Scheme>>>,
) -> CheckResult {
    let mut ctx = InferCtx::new();
    let mut checker = Checker::new(TyEnv::root(&mut ctx), ctx, ty_deps);
    checker.check(stmts)
}

struct Checker {
    env: Rc<RefCell<TyEnv>>,
    ctx: InferCtx,
    declarations: HashMap<String, Scheme>,
    deps: HashMap<Rc<Path>, Rc<HashMap<String, Scheme>>>,
    warnings: Vec<Warning>,
    private_names: HashSet<String>,
}

impl Checker {
    fn new(
        env: Rc<RefCell<TyEnv>>,
        ctx: InferCtx,
        deps: HashMap<Rc<Path>, Rc<HashMap<String, Scheme>>>,
    ) -> Self {
        Self {
            env,
            ctx,
            declarations: HashMap::new(),
            deps,
            warnings: Vec::new(),
            private_names: HashSet::new(),
        }
    }

    fn check(&mut self, stmts: Vec<Located<Stmt>>) -> CheckResult {
        CheckResult {
            stmts: (|| {
                self.hoist_declarations(&stmts)?;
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
            exports: take(&mut self.env.borrow_mut().bindings)
                .into_iter()
                .filter(|(name, _)| !self.private_names.contains(name))
                .collect(),
            warnings: take(&mut self.warnings),
        }
    }

    fn hoist_declarations(&mut self, stmts: &[Located<Stmt>]) -> Result<()> {
        for stmt in stmts {
            if let Stmt::FunctionDeclaration { name, types } = &stmt.node {
                if self.declarations.contains_key(&name.node) {
                    return err!(
                        ErrorKind::DuplicateName,
                        name.loc,
                        format!("`{}` is already declared", name.node)
                    );
                }
                let mut types_iter = types.iter().rev();
                let ret = types_iter
                    .next()
                    .unwrap_or_ice(name.loc, "function declaration has no types");
                let raw_ty = types_iter.fold(ret.clone(), |acc, param| {
                    let loc = param.loc.merge(acc.loc);
                    Ty::Arrow {
                        param: Box::new(param.node.clone()),
                        ret: Box::new(acc.node),
                    }
                    .at(loc)
                });

                let mut vars = HashSet::new();
                raw_ty.node.free_vars(&mut vars);

                let scheme = Scheme {
                    vars: vars.into_iter().collect(),
                    constraints: Vec::new(),
                    ty: raw_ty.node,
                };

                self.declarations.insert(name.node.clone(), scheme);
            }
        }

        for stmt in stmts {
            if let Stmt::FunctionDefinition { name, clauses } = &stmt.node {
                if self.env.borrow().bindings.contains_key(&name.node) {
                    return err!(
                        ErrorKind::DuplicateName,
                        name.loc,
                        format!("`{}` is already defiled", name.node)
                    );
                }
                let arity = clauses.first().map_or(0, |c| c.patterns.len());
                if !clauses.iter().all(|c| c.patterns.len() == arity) {
                    return err!(
                        ErrorKind::ArityMismatch,
                        name.loc,
                        format!("The function {} has mismatched clause arities", name.node)
                    );
                }

                let self_ty = self.declarations.get(&name.node).cloned().map_or_else(
                    || {
                        let param_tys: Vec<Ty> = (0..arity).map(|_| Ty::fresh()).collect();
                        let ret_ty = Ty::fresh();
                        param_tys.iter().rev().fold(ret_ty, |acc, p| Ty::Arrow {
                            param: Box::new(p.clone()),
                            ret: Box::new(acc),
                        })
                    },
                    |scheme| self.instantiate(&scheme),
                );

                self.env.borrow_mut().set_mono(name.node.clone(), self_ty);
            }
        }

        Ok(())
    }

    fn env_free_vars(env: &Rc<RefCell<TyEnv>>) -> HashSet<TyVar> {
        let mut out = HashSet::new();
        for scheme in env.borrow().bindings.values() {
            let mut vars = HashSet::new();
            scheme.ty.free_vars(&mut vars);
            for v in &scheme.vars {
                vars.remove(v);
            }
            out.extend(vars);
        }

        if let Some(parent) = &env.borrow().parent {
            out.extend(Self::env_free_vars(parent));
        }
        out
    }

    fn generalize(&mut self, ty: &Ty) -> Scheme {
        let mut ty_vars = HashSet::new();
        ty.free_vars(&mut ty_vars);
        let env_vars = Self::env_free_vars(&self.env);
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
                        "Ambiguous numeric type, expected Float or Int, found an unresolved generic",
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

    fn bind_pattern(pattern: &Located<Pat>, ty: Ty, bound: &mut HashMap<String, Ty>) -> Result<()> {
        match &pattern.node {
            Pat::Any => Ok(()),
            Pat::EmptyList => {
                let list_ty = Ty::List {
                    elements: Box::new(Ty::fresh()),
                };
                ty.unify(&list_ty, pattern.loc)
            }

            Pat::Param(name) => {
                if bound.contains_key(name) {
                    return err!(
                        ErrorKind::DuplicateBinding,
                        pattern.loc,
                        format!("`{name}` is bound more than once in this pattern")
                    );
                }
                bound.insert(name.clone(), ty);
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
                let mut first_keys: Option<HashSet<String>> = None;
                let mut merged: HashMap<String, Ty> = HashMap::new();

                for alt in patterns {
                    let mut alt_bound = HashMap::new();
                    Self::bind_pattern(alt, ty.clone(), &mut alt_bound)?;

                    let delta_keys: HashSet<String> = alt_bound.keys().cloned().collect();

                    match &first_keys {
                        None => first_keys = Some(delta_keys),
                        Some(keys) if keys != &delta_keys => {
                            return err!(
                                ErrorKind::InconsistentBindings,
                                pattern.loc,
                                "All alternatives in an `|` pattern must bind the same variables"
                            );
                        }
                        _ => {}
                    }

                    for (k, t) in alt_bound {
                        match merged.get(&k) {
                            Some(existing) => existing.unify(&t, pattern.loc)?,
                            None => {
                                merged.insert(k, t);
                            }
                        }
                    }
                }

                bound.extend(merged);
                Ok(())
            }
        }
    }

    fn infer_expr(&mut self, expr: Located<Expr>) -> Result<Located<TypedExpr>> {
        let (kind, ty) = match expr.node {
            Expr::Lit(value) => {
                let ty = Ty::from(&value);
                (TypedExprKind::Lit(value), ty)
            }

            Expr::Ident(name) => {
                let scheme = &self.env.borrow().get(&name).ok_or_else(|| {
                    error!(
                        ErrorKind::InvalidIdentifier,
                        expr.loc,
                        format!("Unknown identifier `{name}`"),
                    )
                })?;
                let bound = self.instantiate(scheme);
                let ty = self.verify_purity(bound, expr.loc)?;
                (TypedExprKind::Ident(name), ty)
            }

            Expr::Unary { op, expr } => {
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

            Expr::Binary { left, op, right } => {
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
            Expr::Call { function, arg } => {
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

            Expr::If {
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

            Expr::Lambda { pattern, body } => {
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

            Expr::List { elements } => {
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

            Expr::Member { receiver, field } => {
                let receiver = Box::new(self.infer_expr(*receiver)?);
                let ty = match &receiver.node.ty {
                    Ty::Module { path } => {
                        let exports = self.deps.get(path).cloned().unwrap_or_ice(
                            receiver.loc,
                            format!("module {path:?} not found in deps"),
                        );
                        let scheme = exports.get(&field.node).ok_or_else(|| {
                            error!(
                                ErrorKind::ModuleNotFound,
                                field.loc,
                                format!("No `{}` exported from module {path:?}", field.node),
                            )
                        })?;
                        let bound = self.instantiate(scheme);
                        self.verify_purity(bound, expr.loc)?
                    }
                    other => {
                        return err!(
                            ErrorKind::UnsupportedExpr,
                            field.loc,
                            format!("Cannot access `.{}` on type {other}", field.node)
                        );
                    }
                };

                (TypedExprKind::Member { receiver, field }, ty)
            }
        };
        Ok(TypedExpr { kind, ty }.at(expr.loc))
    }

    fn infer_stmt(&mut self, stmt: Located<Stmt>) -> Result<Option<Located<TypedStmt>>> {
        let loc = stmt.loc;

        let typed = match stmt.node {
            Stmt::FunctionDeclaration { .. } => return Ok(None),

            Stmt::FunctionDefinition { name, clauses } => {
                let arity = clauses.first().map_or(0, |c| c.patterns.len());
                let declared = self.declarations.get(&name.node).cloned();

                let hoisted = self
                    .env
                    .borrow()
                    .get(&name.node)
                    .unwrap_or_ice(name.loc, format!("`{}` was not hoisted", name.node));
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
                                name.loc,
                                "Function declaration has fewer parameters than the definition"
                            );
                        }
                    }
                }

                let parent_env = self.env.clone();
                self.env = TyEnv::child_of(parent_env.clone());

                let mut typed_clauses = Vec::with_capacity(clauses.len());
                for clause in clauses {
                    let Clause { patterns, body } = clause;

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

                self.env = parent_env;

                let scheme = declared.unwrap_or_else(|| self.generalize(&ty));
                self.env.borrow_mut().set(name.node.clone(), scheme);

                TypedStmt::Function(TypedFunction {
                    name,
                    clauses: typed_clauses,
                    ty,
                })
            }

            Stmt::Expr(expr) => TypedStmt::Expr(self.infer_expr(expr.at(stmt.loc))?.node),

            Stmt::Impure(stmts) => {
                let parent_env = self.env.clone();
                let outer_decls = take(&mut self.declarations);
                let was_pure = self.ctx.pure;

                self.env = TyEnv::child_of(parent_env.clone());
                self.ctx.pure = false;

                let stmts_result = self.infer_block(stmts);

                self.env = parent_env;
                self.declarations = outer_decls;
                self.ctx.pure = was_pure;

                TypedStmt::Block(stmts_result?)
            }

            Stmt::Use { path, name, public } => {
                self.env
                    .borrow_mut()
                    .set_mono(name.node.clone(), Ty::Module { path: path.node });

                if !public {
                    self.private_names.insert(name.node);
                }

                return Ok(None);
            }
        }
        .at(loc);
        Ok(Some(typed))
    }

    fn infer_block(&mut self, stmts: Vec<Located<Stmt>>) -> Result<Vec<Located<TypedStmt>>> {
        self.hoist_declarations(&stmts)?;
        Ok(stmts
            .into_iter()
            .map(|s| self.infer_stmt(s))
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .flatten()
            .collect())
    }

    fn verify_purity(&self, ty: Ty, loc: Loc) -> Result<Ty> {
        match ty {
            Ty::Action { ret } => {
                if self.ctx.pure {
                    return err!(
                        ErrorKind::DisallowedImpureCall,
                        loc,
                        "Cannot call an action from outside an impure block"
                    );
                }
                Ok(*ret)
            }
            other => Ok(other),
        }
    }
}
