pub mod constraint;
pub mod infer_ctx;
pub mod scheme;
pub mod ty_env;

pub use constraint::Constraint;
pub use infer_ctx::InferCtx;
pub use scheme::Scheme;
pub use ty_env::TyEnv;

use crate::{
    diagnostics::{Error, ErrorKind, Result, Warning, WarningKind},
    err,
    model::{
        Expr, Loc, Located, LocatedExt, Stmt, TokenKind, Ty, TypedExpr, TypedExprKind,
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
                    .collect::<Result<Vec<_>>>()?;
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
            other => other.clone(),
        }
    }

    fn occurs(v: usize, ty: &Ty) -> bool {
        match ty {
            Ty::Var(v2) => &v == v2,
            Ty::Arrow { param, ret } => Self::occurs(v, param) || Self::occurs(v, ret),
            Ty::Action { ret } => Self::occurs(v, ret),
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

    fn infer_expr(&mut self, expr: Located<Expr>) -> Result<Located<TypedExpr>> {
        let loc = expr.loc.clone();

        let (kind, ty) = match expr.node {
            Expr::Literal { token } => {
                let ty = match token.node.kind {
                    TokenKind::Integer => Ty::Int,
                    TokenKind::Float => Ty::Float,
                    TokenKind::String => Ty::Str,
                    TokenKind::True | TokenKind::False => Ty::Bool,
                    TokenKind::Null => Ty::Unit,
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

            Expr::Identifier { token } => {
                let name = token.node.get_identifier_name().ok_or_else(|| {
                    Error::with_help(
                        ErrorKind::InvalidToken,
                        token.loc.clone(),
                        "Expected an identifier",
                    )
                })?;

                let scheme = &self.env.borrow().get(&name).ok_or_else(|| {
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
                (TypedExprKind::Identifier { token }, ty)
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

            Expr::Lambda { param, body } => {
                let param_name = param.node.get_identifier_name().ok_or_else(|| {
                    Error::with_help(
                        ErrorKind::InvalidToken,
                        param.loc.clone(),
                        "Lambda parameter must be an identifier",
                    )
                })?;
                let param_ty = self.ctx.fresh();

                let parent_env = self.env.clone();
                self.env = TyEnv::child(parent_env.clone());
                self.env.borrow_mut().set_mono(param_name, param_ty.clone());

                let body = Box::new(self.infer_expr(*body)?);
                self.env = parent_env;

                let ty = Ty::Arrow {
                    param: Box::new(self.apply(&param_ty)),
                    ret: Box::new(body.node.ty.clone()),
                };

                (TypedExprKind::Lambda { param, body }, ty)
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

    fn infer_stmt(&mut self, stmt: Located<Stmt>) -> Result<Located<TypedStmt>> {
        let loc = stmt.loc.clone();

        Ok(match stmt.node {
            Stmt::FunctionDeclaration { name, types } => {
                TypedStmt::FunctionDeclaration { name, types }
            }

            Stmt::FunctionDefinition {
                name,
                parameter,
                body,
            } => {
                let fn_name = name.node.get_identifier_name().ok_or_else(|| {
                    Error::with_help(
                        ErrorKind::InvalidToken,
                        name.loc.clone(),
                        "Function name must be an identifier",
                    )
                })?;
                let param_name = parameter.node.get_identifier_name().ok_or_else(|| {
                    Error::with_help(
                        ErrorKind::InvalidToken,
                        parameter.loc.clone(),
                        "Function parameter must be an identifier",
                    )
                })?;

                let param_ty = self.ctx.fresh();
                let ret_ty = self.ctx.fresh();
                let self_ty = Ty::Arrow {
                    param: Box::new(param_ty.clone()),
                    ret: Box::new(ret_ty.clone()),
                };

                let parent_env = self.env.clone();
                self.env = TyEnv::child(parent_env.clone());
                self.env
                    .borrow_mut()
                    .set_mono(fn_name.clone(), self_ty.clone());
                self.env.borrow_mut().set_mono(param_name, param_ty);

                let body = self.infer_expr(body)?;
                self.unify(&body.node.ty, &ret_ty, body.loc.clone())?;
                let final_ty = self.apply(&self_ty);

                self.env = parent_env;

                let scheme = self.generalize(&final_ty);
                self.env.borrow_mut().set(fn_name, scheme);

                TypedStmt::FunctionDefinition {
                    name,
                    parameter,
                    body,
                }
            }

            Stmt::Expr { expr } => TypedStmt::Expr {
                expr: self.infer_expr(expr)?,
            },

            Stmt::Procedure { name, stmts } => {
                let parent_env = self.env.clone();
                self.env = TyEnv::child(parent_env.clone());
                let was_pure = self.ctx.pure;
                self.ctx.pure = false;

                let mut typed_stmts = Vec::with_capacity(stmts.len());
                for stmt in stmts {
                    typed_stmts.push(self.infer_stmt(stmt)?);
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
                    name.clone(),
                    Ty::Module {
                        path: path.node.clone(),
                        exports,
                    },
                );

                if !public {
                    self.private_names.insert(name.clone());
                }

                TypedStmt::Use { path, name, public }
            }

            Stmt::VariableDefinition { name, body } => {
                let var_name = name.node.get_identifier_name().ok_or_else(|| {
                    Error::with_help(
                        ErrorKind::InvalidToken,
                        name.loc.clone(),
                        "Variable name must be an identifier",
                    )
                })?;

                let body = self.infer_expr(body)?;
                let scheme = self.generalize(&body.node.ty);
                self.env.borrow_mut().set(var_name, scheme);
                TypedStmt::VariableDefinition { name, body }
            }
        }
        .at(loc))
    }
}
