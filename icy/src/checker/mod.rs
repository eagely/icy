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
    checker::exhaustiveness::Ctor,
    diagnostics::{Error, ErrorKind, Result, Warning, WarningKind},
    err,
    model::{
        Clause,
        Expr::{self},
        Lit, Loc, Located, LocatedExt, Pat, Stmt, TokenKind, TokenValue, Ty, TypedClause,
        TypedExpr, TypedExprKind,
        typed_stmt::TypedStmt,
    },
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    mem::take,
    path::Path,
    rc::Rc,
};

pub struct Checker {
    env: Rc<RefCell<TyEnv>>,
    ctx: InferCtx,
    declarations: HashMap<String, Scheme>,
    deps: HashMap<Rc<Path>, Rc<HashMap<String, Scheme>>>,
    warnings: Vec<Warning>,
    private_names: HashSet<String>,
}

pub struct CheckResult {
    pub stmts: Result<Vec<Located<TypedStmt>>>,
    pub exports: HashMap<String, Scheme>,
    pub warnings: Vec<Warning>,
}

impl Checker {
    pub fn new(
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

    pub fn check(&mut self, stmts: Vec<Located<Stmt>>) -> CheckResult {
        CheckResult {
            stmts: (|| {
                let stmts = stmts
                    .into_iter()
                    .map(|s| self.infer_stmt(s))
                    .collect::<Result<Vec<Option<_>>>>()?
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

    fn apply(&self, ty: &Ty) -> Ty {
        match ty {
            Ty::Var(v) => self
                .ctx
                .subst
                .get(v)
                .as_ref()
                .map_or(Ty::Var(*v), |t| self.apply(t)),
            Ty::Arrow { param, ret } => Ty::Arrow {
                param: Box::new(self.apply(param)),
                ret: Box::new(self.apply(ret)),
            },
            Ty::Action { ret } => Ty::Action {
                ret: Box::new(self.apply(ret)),
            },
            Ty::List { elements } => Ty::List {
                elements: Box::new(self.apply(elements)),
            },
            other => other.clone(),
        }
    }

    fn occurs(v: usize, ty: &Ty) -> bool {
        match ty {
            Ty::Var(v2) => &v == v2,
            Ty::Arrow { param, ret } => Self::occurs(v, param) || Self::occurs(v, ret),
            Ty::Action { ret } => Self::occurs(v, ret),
            Ty::List { elements } => Self::occurs(v, elements),
            _ => false,
        }
    }

    fn free_vars(&self, ty: &Ty, out: &mut HashSet<usize>) {
        match self.apply(ty) {
            Ty::Var(v) => {
                out.insert(v);
            }
            Ty::Arrow { param, ret } => {
                self.free_vars(&param, out);
                self.free_vars(&ret, out);
            }
            Ty::Action { ret } => {
                self.free_vars(&ret, out);
            }
            Ty::List { elements } => {
                self.free_vars(&elements, out);
            }
            _ => {}
        }
    }

    fn env_free_vars(&self, env: &Rc<RefCell<TyEnv>>) -> HashSet<usize> {
        let mut out = HashSet::new();
        for scheme in env.borrow().bindings.values() {
            let mut vars = HashSet::new();
            self.free_vars(&scheme.ty, &mut vars);
            for v in &scheme.vars {
                vars.remove(v);
            }
            out.extend(vars);
        }

        if let Some(parent) = &env.borrow().parent {
            out.extend(self.env_free_vars(parent));
        }
        out
    }

    fn unify(&mut self, a: &Ty, b: &Ty, loc: Rc<Loc>) -> Result<()> {
        let a = self.apply(a);
        let b = self.apply(b);
        match (a, b) {
            (Ty::Var(v1), Ty::Var(v2)) if v1 == v2 => Ok(()),
            (Ty::Var(v), ty) | (ty, Ty::Var(v)) => {
                if Self::occurs(v, &ty) {
                    err!(ErrorKind::InfiniteType, loc)
                } else {
                    self.ctx.subst.insert(v, ty);
                    Ok(())
                }
            }
            (Ty::Int, Ty::Int)
            | (Ty::Bool, Ty::Bool)
            | (Ty::Str, Ty::Str)
            | (Ty::Float, Ty::Float)
            | (Ty::Unit, Ty::Unit) => Ok(()),
            (Ty::Arrow { param: p1, ret: r1 }, Ty::Arrow { param: p2, ret: r2 }) => {
                self.unify(&p1, &p2, loc.clone())?;
                self.unify(&r1, &r2, loc)
            }
            (Ty::Action { ret: r1 }, Ty::Action { ret: r2 }) => self.unify(&r1, &r2, loc),
            (Ty::List { elements: e1 }, Ty::List { elements: e2 }) => self.unify(&e1, &e2, loc),
            (t1, t2) => err!(
                ErrorKind::TypeMismatch,
                loc,
                format!("Mismatched types, expected {t1}, found {t2}"),
            ),
        }
    }

    fn generalize(&mut self, ty: &Ty) -> Scheme {
        let mut ty_vars = HashSet::new();
        self.free_vars(ty, &mut ty_vars);
        let env_vars = self.env_free_vars(&self.env);
        let vars: Vec<usize> = ty_vars.difference(&env_vars).copied().collect();

        let (mine, rest) = take(&mut self.ctx.constraints)
            .into_iter()
            .partition(|constraint| match constraint.node {
                Constraint::Addable(v) => match self.apply(&Ty::Var(v)) {
                    Ty::Var(resolved) => vars.contains(&resolved),
                    _ => false,
                },
            });
        self.ctx.constraints = rest;
        Scheme {
            vars,
            constraints: mine,
            ty: self.apply(ty),
        }
    }

    fn substitute_vars(ty: &Ty, mapping: &HashMap<usize, Ty>) -> Ty {
        match ty {
            Ty::Var(v) => mapping.get(v).cloned().unwrap_or(Ty::Var(*v)),
            Ty::Arrow { param, ret } => Ty::Arrow {
                param: Box::new(Self::substitute_vars(param, mapping)),
                ret: Box::new(Self::substitute_vars(ret, mapping)),
            },
            Ty::Action { ret } => Ty::Action {
                ret: Box::new(Self::substitute_vars(ret, mapping)),
            },
            Ty::List { elements } => Ty::List {
                elements: Box::new(Self::substitute_vars(elements, mapping)),
            },
            other => other.clone(),
        }
    }

    fn resolve_ty(&mut self, ty: &Ty, vars: &mut HashMap<String, usize>) -> Ty {
        match ty {
            Ty::Named { name } => {
                let v = *vars.entry(name.clone()).or_insert(self.ctx.fresh_id());
                Ty::Var(v)
            }
            Ty::Arrow { param, ret } => Ty::Arrow {
                param: Box::new(self.resolve_ty(param, vars)),
                ret: Box::new(self.resolve_ty(ret, vars)),
            },
            Ty::Action { ret } => Ty::Action {
                ret: Box::new(self.resolve_ty(ret, vars)),
            },
            Ty::List { elements } => Ty::List {
                elements: Box::new(self.resolve_ty(elements, vars)),
            },
            other => other.clone(),
        }
    }

    fn instantiate(&mut self, scheme: &Scheme) -> Ty {
        let mapping: HashMap<usize, Ty> =
            scheme.vars.iter().map(|&v| (v, self.ctx.fresh())).collect();
        for constraint in &scheme.constraints {
            match constraint.node {
                Constraint::Addable(v) => {
                    if let Some(Ty::Var(fresh)) = mapping.get(&v) {
                        self.ctx
                            .constraints
                            .push(Constraint::Addable(*fresh).at(constraint.loc.clone()));
                    }
                }
            }
        }
        Self::substitute_vars(&self.apply(&scheme.ty), &mapping)
    }

    fn check_constraints(&mut self) -> Result<()> {
        for c in take(&mut self.ctx.constraints) {
            let Constraint::Addable(v) = c.node;
            match self.apply(&Ty::Var(v)) {
                Ty::Int | Ty::Str => {}
                Ty::Var(v) => {
                    self.warnings.push(Warning::with_help(
                        WarningKind::UnusedGeneric,
                        c.loc.clone(),
                        format!("Ambiguous types for '+', expected Int or Str, found unresolved generic type 't{v}")
                    ));
                }
                other => {
                    return err!(
                        ErrorKind::TypeMismatch,
                        c.loc,
                        format!("Incorrect types for '+', expected Int or Str, found {other}")
                    );
                }
            }
        }
        Ok(())
    }

    fn is_irrefutable(&self, pattern: &Pat) -> bool {
        match pattern {
            Pat::Any | Pat::Param { .. } => true,
            Pat::Group { patterns } => patterns.iter().any(|p| self.is_irrefutable(&p.node)),
            _ => false,
        }
    }

    fn check_exhaustiveness(
        &self,
        definitions: &[TypedClause],
        param_tys: &[Ty],
        loc: Rc<Loc>,
    ) -> Result<()> {
        let rows: Vec<Vec<Pat>> = definitions
            .iter()
            .map(|c| c.patterns.iter().map(|p| p.node.clone()).collect())
            .collect();

        if let Some(witness) = self.find_unmatched_matrix(&rows, param_tys) {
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

    fn find_unmatched_matrix(&self, rows: &[Vec<Pat>], tys: &[Ty]) -> Option<Vec<String>> {
        if tys.is_empty() {
            return if rows.is_empty() {
                Some(Vec::new())
            } else {
                None
            };
        }

        if rows
            .iter()
            .any(|row| row.iter().all(|p| self.is_irrefutable(p)))
        {
            return None;
        }

        let rows = Self::expand_first_column(rows);
        let first_ty = self.apply(&tys[0]);
        let rest_tys = &tys[1..];

        match Ctor::of(&first_ty) {
            None => {
                let default_rows: Vec<Vec<Pat>> = rows
                    .iter()
                    .filter(|row| self.is_irrefutable(&row[0]))
                    .map(|row| row[1..].to_vec())
                    .collect();

                self.find_unmatched_matrix(&default_rows, rest_tys)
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

                    let sub_tys: Vec<Ty> = ctor
                        .field_tys(&first_ty)
                        .into_iter()
                        .chain(rest_tys.iter().cloned())
                        .collect();

                    if let Some(mut witness) = self.find_unmatched_matrix(&spec_rows, &sub_tys) {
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
            (Pat::Any | Pat::Param { .. }, _) => Some(vec![Pat::Any; ctor.arity()]),
            (
                Pat::Lit {
                    value: Lit::Bool(true),
                },
                Ctor::True,
            ) => Some(Vec::new()),
            (
                Pat::Lit {
                    value: Lit::Bool(false),
                },
                Ctor::False,
            ) => Some(Vec::new()),
            (Pat::EmptyList, Ctor::Empty) => Some(Vec::new()),
            (Pat::Cons { x, xs }, Ctor::Cons) => Some(vec![x.node.clone(), xs.node.clone()]),
            (Pat::Group { .. }, _) => {
                unreachable!("Group patterns are expanded before specialization")
            }
            _ => None,
        }
    }

    fn bind_pattern(
        &mut self,
        pattern: &Located<Pat>,
        ty: Ty,
        bound: &mut HashMap<String, Ty>,
    ) -> Result<()> {
        match &pattern.node {
            Pat::Any => Ok(()),
            Pat::EmptyList => {
                let list_ty = Ty::List {
                    elements: Box::new(self.ctx.fresh()),
                };
                self.unify(&ty, &list_ty, pattern.loc.clone())
            }

            Pat::Param { name } => {
                if bound.contains_key(name) {
                    return err!(
                        ErrorKind::DuplicateBinding,
                        pattern.loc.clone(),
                        format!("'{name}' is bound more than once in this pattern")
                    );
                }
                bound.insert(name.clone(), ty);
                Ok(())
            }

            Pat::Lit { value } => {
                let lit_ty = match value {
                    Lit::Int(_) => Ty::Int,
                    Lit::Float(_) => Ty::Float,
                    Lit::Str(_) => Ty::Str,
                    Lit::Bool(_) => Ty::Bool,
                };
                self.unify(&ty, &lit_ty, pattern.loc.clone())
            }

            Pat::Cons { x, xs } => {
                let elem_ty = self.ctx.fresh();
                let list_ty = Ty::List {
                    elements: Box::new(elem_ty.clone()),
                };
                self.unify(&ty, &list_ty, pattern.loc.clone())?;
                self.bind_pattern(x, elem_ty, bound)?;
                self.bind_pattern(xs, list_ty, bound)
            }

            Pat::Group { patterns } => {
                let mut first_keys: Option<HashSet<String>> = None;
                let mut merged: HashMap<String, Ty> = HashMap::new();

                for alt in patterns {
                    let mut alt_bound = HashMap::new();
                    self.bind_pattern(alt, ty.clone(), &mut alt_bound)?;

                    let delta_keys: HashSet<String> = alt_bound.keys().cloned().collect();

                    match &first_keys {
                        None => first_keys = Some(delta_keys),
                        Some(keys) if keys != &delta_keys => {
                            return err!(
                                ErrorKind::InconsistentBindings,
                                pattern.loc.clone(),
                                "All alternatives in an `|` pattern must bind the same variables"
                            );
                        }
                        _ => {}
                    }

                    for (k, t) in alt_bound {
                        match merged.get(&k) {
                            Some(existing) => self.unify(existing, &t, pattern.loc.clone())?,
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
        let loc = expr.loc.clone();

        let (kind, ty) = match expr.node {
            Expr::Literal { token } => {
                let ty = match &token.node.value {
                    TokenValue::Literal(literal) => match literal {
                        Lit::Int(_) => Ty::Int,
                        Lit::Float(_) => Ty::Float,
                        Lit::Str(_) => Ty::Str,
                        Lit::Bool(_) => Ty::Bool,
                    },
                    _ => {
                        return err!(
                            ErrorKind::UnsupportedExpr,
                            loc,
                            "Token is not a valid literal",
                        );
                    }
                };
                (TypedExprKind::Literal { token }, ty)
            }

            Expr::Ident { token } => {
                let name = token.expect_ident_name("Expected an identifier")?;

                let scheme = &self.env.borrow().get(&name.node).ok_or_else(|| {
                    Error::with_help(
                        ErrorKind::InvalidIdentifier,
                        token.loc.clone(),
                        format!("Unknown identifier '{name}'"),
                    )
                })?;
                let bound = self.instantiate(scheme);

                let ty = match bound {
                    Ty::Action { ret } => {
                        if self.ctx.pure {
                            return err!(
                                ErrorKind::DisallowedImpureCall,
                                token.loc,
                                "Cannot call an action from outside a procedure"
                            );
                        }
                        *ret
                    }
                    other => other,
                };
                (TypedExprKind::Ident { token }, ty)
            }

            Expr::Unary { op, expr } => {
                let expr = Box::new(self.infer_expr(*expr)?);

                let ty = match op.node.kind {
                    TokenKind::Bang => {
                        self.unify(&expr.node.ty, &Ty::Bool, loc.clone())?;
                        Ty::Bool
                    }
                    TokenKind::Minus => {
                        self.unify(&expr.node.ty, &Ty::Int, loc.clone())?;
                        Ty::Int
                    }
                    _ => {
                        return err!(
                            ErrorKind::UnsupportedExpr,
                            op.loc.clone(),
                            format!("Unsupported unary operator: {:?}", op.node.kind)
                        );
                    }
                };
                (TypedExprKind::Unary { op, expr }, ty)
            }

            Expr::Binary { left, op, right } => {
                let left = Box::new(self.infer_expr(*left)?);
                let right = Box::new(self.infer_expr(*right)?);
                let left_ty = self.apply(&left.node.ty);
                let right_ty = self.apply(&right.node.ty);

                self.unify(&left_ty, &right_ty, loc.clone())?;
                let operand = self.apply(&left_ty);

                let kind = op.node.kind;

                let ty = match kind {
                    TokenKind::Plus => match operand {
                        Ty::Int => Ty::Int,
                        Ty::Str => Ty::Str,
                        Ty::Var(v) => {
                            self.ctx
                                .constraints
                                .push(Constraint::Addable(v).at(op.loc.clone()));
                            Ty::Var(v)
                        }
                        _ => {
                            return err!(
                                ErrorKind::TypeMismatch,
                                loc,
                                format!(
                                    "Incorrect types for '{kind}', expected Int or Str, found {operand}"
                                )
                            );
                        }
                    },
                    TokenKind::Minus
                    | TokenKind::Star
                    | TokenKind::StarStar
                    | TokenKind::Slash
                    | TokenKind::Percent => {
                        match self.unify(&operand, &Ty::Int, loc.clone()) {
                            Ok(a) => a,
                            Err(e) if e.kind == ErrorKind::TypeMismatch => {
                                return err!(
                                    ErrorKind::TypeMismatch,
                                    op.loc,
                                    format!(
                                        "Incorrect types for '{kind}', expected Int, found {operand}",
                                    )
                                );
                            }
                            Err(e) => return Err(e),
                        }
                        Ty::Int
                    }
                    TokenKind::Ampersand | TokenKind::Pipe | TokenKind::Caret => match operand {
                        Ty::Bool => Ty::Bool,
                        Ty::Int => Ty::Int,
                        _ => {
                            return err!(
                                ErrorKind::TypeMismatch,
                                loc,
                                format!(
                                    "Incorrect types for '{kind}', expected Bool or Int, found {operand}"
                                )
                            );
                        }
                    },
                    TokenKind::EqualEqual | TokenKind::BangEqual => Ty::Bool,
                    TokenKind::Greater
                    | TokenKind::GreaterEqual
                    | TokenKind::Less
                    | TokenKind::LessEqual => match operand {
                        Ty::Bool | Ty::Int => Ty::Bool,
                        _ => {
                            return err!(
                                ErrorKind::TypeMismatch,
                                loc,
                                format!(
                                    "Incorrect types for '{kind}', expected Bool or Int, found {operand}"
                                )
                            );
                        }
                    },
                    _ => {
                        return err!(
                            ErrorKind::UnsupportedExpr,
                            loc,
                            format!("Unsupported binary operator: {op}")
                        );
                    }
                };

                (TypedExprKind::Binary { left, op, right }, ty)
            }
            Expr::Call { function, arg } => {
                let function = Box::new(self.infer_expr(*function)?);
                let arg = Box::new(self.infer_expr(*arg)?);
                let ret_ty = self.ctx.fresh();
                self.unify(
                    &function.node.ty,
                    &Ty::Arrow {
                        param: Box::new(arg.node.ty.clone()),
                        ret: Box::new(ret_ty.clone()),
                    },
                    loc.clone(),
                )?;
                let ty = self.apply(&ret_ty);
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
                    self.unify(&condition.node.ty, &Ty::Bool, condition.loc.clone())?;
                    let body = self.infer_expr(body)?;
                    self.unify(&body.node.ty, &result_ty, body.loc.clone())?;
                    typed_branches.push((condition, body));
                }

                let ty = self.apply(&result_ty);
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

                let param_ty = self.ctx.fresh();

                self.env = TyEnv::child_of(parent_env.clone());
                let mut bound = HashMap::new();
                self.bind_pattern(&pattern, param_ty.clone(), &mut bound)?;
                for (name, ty) in bound {
                    self.env.borrow_mut().set_mono(name, ty);
                }

                let body = Box::new(self.infer_expr(*body)?);
                self.env = parent_env;

                let ty = Ty::Arrow {
                    param: Box::new(self.apply(&param_ty)),
                    ret: Box::new(body.node.ty.clone()),
                };

                (TypedExprKind::Lambda { pattern, body }, ty)
            }

            Expr::List { elements } => {
                if elements.is_empty() {
                    (
                        TypedExprKind::List {
                            elements: Vec::new(),
                        },
                        Ty::List {
                            elements: Box::new(self.ctx.fresh()),
                        },
                    )
                } else {
                    let mut elements = elements.into_iter();
                    let first = self.infer_expr(
                        elements
                            .next()
                            .expect("The list was confirmed to be non-empty in the above if"),
                    )?;
                    let first_ty = self.apply(&first.node.ty);

                    (
                        TypedExprKind::List {
                            elements: std::iter::once(Ok(first))
                                .chain(elements.map(|e| {
                                    let e = self.infer_expr(e)?;
                                    let e_ty = self.apply(&e.node.ty);
                                    self.unify(&first_ty, &e_ty, loc.clone())?;
                                    Ok(e)
                                }))
                                .collect::<Result<Vec<_>>>()?,
                        },
                        Ty::List {
                            elements: Box::new(first_ty),
                        },
                    )
                }
            }

            Expr::Member { receiver, field } => {
                let receiver = Box::new(self.infer_expr(*receiver)?);
                let ty = match &receiver.node.ty {
                    Ty::Module { path, exports } => {
                        let scheme = exports.get(&field.node).ok_or_else(|| {
                            Error::with_help(
                                ErrorKind::ModuleNotFound,
                                loc.clone(),
                                format!("No '{}' exported from module {path:?}", field.node),
                            )
                        })?;
                        self.instantiate(&scheme)
                    }
                    other => {
                        return err!(
                            ErrorKind::UnsupportedExpr,
                            loc.clone(),
                            format!("Cannot access '.{}' on type {other}", field.node)
                        );
                    }
                };
                (TypedExprKind::Member { receiver, field }, ty)
            }
        };
        Ok(TypedExpr { kind, ty }.at(loc))
    }

    fn infer_stmt(&mut self, stmt: Located<Stmt>) -> Result<Option<Located<TypedStmt>>> {
        let loc = stmt.loc.clone();

        Ok(Some(
            match stmt.node {
                Stmt::FunctionDeclaration { name, types } => {
                    let mut types = types.into_iter().rev();
                    let ret = types
                        .next()
                        .expect("there is guaranteed to be at least one type");
                    let raw_ty = types.fold(ret, |acc, param| {
                        Ty::Arrow {
                            param: Box::new(param.node),
                            ret: Box::new(acc.node),
                        }
                        .at(param.loc)
                    });

                    let mut name_map = HashMap::new();
                    let resolved_ty = self.resolve_ty(&raw_ty.node, &mut name_map);

                    let scheme = Scheme {
                        vars: name_map.values().copied().collect(),
                        constraints: Vec::new(),
                        ty: resolved_ty,
                    };
                    self.declarations.insert(name.node, scheme);

                    return Ok(None);
                }

                Stmt::FunctionDefinition { name, clauses } => {
                    let arity = clauses.first().map_or(0, |c| c.patterns.len());
                    let declared = self.declarations.get(&name.node).cloned();
                    let (param_tys, ret_ty, self_ty) = match &declared {
                        Some(scheme) => {
                            let mut ty = self.instantiate(scheme);
                            let mut param_tys = Vec::with_capacity(arity);
                            for _ in 0..arity {
                                match ty {
                                    Ty::Arrow { param, ret } => {
                                        param_tys.push(*param);
                                        ty = *ret;
                                    }
                                    _ => return err!(
                                        ErrorKind::TypeMismatch,
                                        name.loc,
                                        "Arity of function declaration does not match function definition"
                                    )
                                }
                            }
                            let ret_ty = ty;
                            let self_ty =
                                param_tys
                                    .iter()
                                    .rev()
                                    .fold(ret_ty.clone(), |acc, p| Ty::Arrow {
                                        param: Box::new(p.clone()),
                                        ret: Box::new(acc),
                                    });
                            (param_tys, ret_ty, self_ty)
                        }
                        None => {
                            let param_tys: Vec<Ty> = (0..arity).map(|_| self.ctx.fresh()).collect();
                            let ret_ty = self.ctx.fresh();
                            let self_ty =
                                param_tys
                                    .iter()
                                    .rev()
                                    .fold(ret_ty.clone(), |acc, p| Ty::Arrow {
                                        param: Box::new(p.clone()),
                                        ret: Box::new(acc),
                                    });
                            (param_tys, ret_ty, self_ty)
                        }
                    };

                    let parent_env = self.env.clone();
                    self.env = TyEnv::child_of(parent_env.clone());
                    self.env
                        .borrow_mut()
                        .set_mono(name.node.clone(), self_ty.clone());

                    let mut typed_clauses = Vec::with_capacity(clauses.len());
                    for clause in clauses {
                        let Clause { patterns, body } = clause;

                        let fn_env = self.env.clone();
                        self.env = TyEnv::child_of(fn_env.clone());

                        for (pat, param_ty) in patterns.iter().zip(&param_tys) {
                            // <-- zip, not one shared ty
                            let mut bound = HashMap::new();
                            self.bind_pattern(pat, param_ty.clone(), &mut bound)?;
                            for (name, ty) in bound {
                                self.env.borrow_mut().set_mono(name, ty);
                            }
                        }

                        let body = self.infer_expr(body)?;
                        self.unify(&body.node.ty, &ret_ty, body.loc.clone())?;

                        self.env = fn_env;
                        typed_clauses.push(TypedClause { patterns, body });
                    }

                    self.check_exhaustiveness(&typed_clauses, &param_tys, loc.clone())?;
                    let final_ty = self.apply(&self_ty);

                    self.env = parent_env;

                    let scheme = declared.unwrap_or_else(|| self.generalize(&final_ty));
                    self.env.borrow_mut().set(name.node.clone(), scheme);

                    TypedStmt::FunctionDefinition {
                        name,
                        clauses: typed_clauses,
                    }
                }

                Stmt::Expr { expr } => TypedStmt::Expr {
                    expr: self.infer_expr(expr)?,
                },

                Stmt::Procedure { name, stmts } => {
                    let parent_env = self.env.clone();
                    self.env = TyEnv::child_of(parent_env.clone());
                    let was_pure = self.ctx.pure;
                    self.ctx.pure = false;

                    let mut typed_stmts = Vec::with_capacity(stmts.len());
                    for stmt in stmts {
                        typed_stmts.extend(self.infer_stmt(stmt)?);
                    }

                    self.env = parent_env;

                    self.ctx.pure = was_pure;
                    TypedStmt::Procedure {
                        name,
                        stmts: typed_stmts,
                    }
                }

                Stmt::Use { path, name, public } => {
                    let exports = self.deps.get(&path.node).cloned().ok_or_else(|| {
                        Error::with_help(
                            ErrorKind::ModuleNotFound,
                            path.loc.clone(),
                            format!("Internal error: module {:?} not found in deps", path.node),
                        )
                    })?;
                    self.env.borrow_mut().set_mono(
                        name.node.clone(),
                        Ty::Module {
                            path: path.node.clone(),
                            exports,
                        },
                    );

                    if !public {
                        self.private_names.insert(name.node.clone());
                    }

                    TypedStmt::Use { path, name, public }
                }

                Stmt::VariableDefinition { name, body } => {
                    let body = self.infer_expr(body)?;
                    let scheme = self.generalize(&body.node.ty);
                    self.env.borrow_mut().set(name.node.clone(), scheme);
                    TypedStmt::VariableDefinition { name, body }
                }
            }
            .at(loc),
        ))
    }
}
