mod mono_expr;
mod mono_stmt;
mod mono_ty;

pub use mono_expr::{MonoExpr, MonoExprKind};
pub use mono_stmt::{MonoFunction, MonoStmt};
pub use mono_ty::MonoTy;

use crate::{
    cir::{CirExpr, CirExprKind, CirFunction, CirStmt},
    model::{Located, LocatedExt as _, Ty, TyVar},
};
use std::collections::HashMap;

pub fn monomorphize(program: Vec<Located<CirStmt>>) -> Vec<Located<MonoStmt>> {
    Monomorphizer::new().monomorphize_stmts(program)
}

struct Monomorphizer {
    templates: HashMap<String, Located<Template>>,
    instances: HashMap<(String, Vec<Ty>), String>,
    generated: Vec<Located<MonoStmt>>,
}

#[derive(Debug, Clone)]
struct Template {
    body: Located<CirExpr>,
    param_types: Vec<Ty>,
    ret_ty: Ty,
}

impl Monomorphizer {
    fn new() -> Self {
        Self {
            templates: HashMap::new(),
            instances: HashMap::new(),
            generated: Vec::new(),
        }
    }

    fn monomorphize_stmts(&mut self, stmts: Vec<Located<CirStmt>>) -> Vec<Located<MonoStmt>> {
        let mut concrete: Vec<Located<CirStmt>> = Vec::new();
        for stmt in stmts {
            self.collect(stmt, &mut concrete);
        }

        let subst = HashMap::new();
        let rewritten: Vec<Located<MonoStmt>> = concrete
            .into_iter()
            .map(|stmt| self.rewrite_stmt(stmt, &subst))
            .collect();

        let mut out = std::mem::take(&mut self.generated);
        out.extend(rewritten);
        out
    }

    fn rewrite_stmt(
        &mut self,
        stmt: Located<CirStmt>,
        subst: &HashMap<TyVar, Ty>,
    ) -> Located<MonoStmt> {
        let Located { node, loc } = stmt;

        let mono = match node {
            CirStmt::Expr(expr) => MonoStmt::Expr(self.rewrite_expr(expr.at(loc), subst).node),

            CirStmt::Function(CirFunction {
                name,
                body,
                param_types,
                ret_ty,
            }) => MonoStmt::Function(MonoFunction {
                name,
                body: self.rewrite_expr(body, subst),
                param_types: param_types.iter().map(|t| to_mono_ty(t, subst)).collect(),
                ret_ty: to_mono_ty(&ret_ty, subst),
            }),

            CirStmt::Block(stmts) => MonoStmt::Block(
                stmts
                    .into_iter()
                    .map(|s| self.rewrite_stmt(s, subst))
                    .collect(),
            ),
        };

        Located { node: mono, loc }
    }

    fn collect(&mut self, stmt: Located<CirStmt>, concrete: &mut Vec<Located<CirStmt>>) {
        match stmt.node {
            CirStmt::Function(CirFunction {
                name,
                body,
                param_types,
                ret_ty,
            }) if param_types.iter().any(contains_var) || contains_var(&ret_ty) => {
                self.templates.insert(
                    name.node,
                    Template {
                        body,
                        param_types,
                        ret_ty,
                    }
                    .at(stmt.loc),
                );
            }
            CirStmt::Block(stmts) => {
                let mut inner = Vec::new();
                for s in stmts {
                    self.collect(s, &mut inner);
                }
                concrete.push(CirStmt::Block(inner).at(stmt.loc));
            }
            _ => concrete.push(stmt),
        }
    }

    fn rewrite_expr(
        &mut self,
        expr: Located<CirExpr>,
        subst: &HashMap<TyVar, Ty>,
    ) -> Located<MonoExpr> {
        let Located { node, loc } = expr;
        let CirExpr { kind, ty } = node;

        let mono_kind = match kind {
            CirExprKind::Lit(value) => MonoExprKind::Lit(value),

            CirExprKind::Ident(name) => MonoExprKind::Ident(name),

            CirExprKind::Param(i) => MonoExprKind::Param(i),

            CirExprKind::Unary { op, expr } => MonoExprKind::Unary {
                op,
                expr: Box::new(self.rewrite_expr(*expr, subst)),
            },

            CirExprKind::Binary { left, op, right } => MonoExprKind::Binary {
                left: Box::new(self.rewrite_expr(*left, subst)),
                op,
                right: Box::new(self.rewrite_expr(*right, subst)),
            },

            CirExprKind::If {
                branches,
                otherwise,
            } => MonoExprKind::If {
                branches: branches
                    .into_iter()
                    .map(|(c, b)| (self.rewrite_expr(c, subst), self.rewrite_expr(b, subst)))
                    .collect(),
                otherwise: Box::new(self.rewrite_expr(*otherwise, subst)),
            },

            CirExprKind::Lambda { pattern, body } => MonoExprKind::Lambda {
                pattern,
                body: Box::new(self.rewrite_expr(*body, subst)),
            },

            CirExprKind::List { elements } => MonoExprKind::List {
                elements: elements
                    .into_iter()
                    .map(|e| self.rewrite_expr(e, subst))
                    .collect(),
            },

            CirExprKind::IsNil(expr) => {
                MonoExprKind::IsNil(Box::new(self.rewrite_expr(*expr, subst)))
            }

            CirExprKind::Head(expr) => {
                MonoExprKind::Head(Box::new(self.rewrite_expr(*expr, subst)))
            }

            CirExprKind::Tail(expr) => {
                MonoExprKind::Tail(Box::new(self.rewrite_expr(*expr, subst)))
            }

            CirExprKind::Member { receiver, field } => MonoExprKind::Member {
                receiver: Box::new(self.rewrite_expr(*receiver, subst)),
                field,
            },

            CirExprKind::LetIn {
                let_name,
                let_value,
                in_body,
            } => MonoExprKind::LetIn {
                let_name,
                let_value: Box::new(self.rewrite_expr(*let_value, subst)),
                in_body: Box::new(self.rewrite_expr(*in_body, subst)),
            },

            CirExprKind::ExhaustiveMatch { branches } => MonoExprKind::ExhaustiveMatch {
                branches: branches
                    .into_iter()
                    .map(|(c, b)| (self.rewrite_expr(c, subst), self.rewrite_expr(b, subst)))
                    .collect(),
            },

            CirExprKind::Call { function, args } => {
                let concrete_arg_tys: Vec<_> =
                    args.iter().map(|a| resolve_ty(&a.node.ty, subst)).collect();

                let mono_args = args
                    .into_iter()
                    .map(|a| self.rewrite_expr(a, subst))
                    .collect();
                let mono_functon = self.rewrite_callee(*function, &concrete_arg_tys, subst);

                MonoExprKind::Call {
                    function: Box::new(mono_functon),
                    args: mono_args,
                }
            }
        };

        Located {
            node: MonoExpr {
                kind: mono_kind,
                ty: to_mono_ty(&ty, subst),
            },
            loc,
        }
    }

    fn rewrite_callee(
        &mut self,
        function: Located<CirExpr>,
        concrete_arg_tys: &[Ty],
        subst: &HashMap<TyVar, Ty>,
    ) -> Located<MonoExpr> {
        if let CirExprKind::Ident(ref name) = function.node.kind
            && self.templates.contains_key(name)
        {
            let mangled = self.instantiate(name, concrete_arg_tys);
            let ty = to_mono_ty(&function.node.ty, subst);
            return MonoExpr::new(MonoExprKind::Ident(mangled), ty).at(function.loc);
        }
        self.rewrite_expr(function, subst)
    }

    fn instantiate(&mut self, name: &str, concrete_arg_tys: &[Ty]) -> String {
        let key = (name.to_string(), concrete_arg_tys.to_vec());
        if let Some(existing) = self.instances.get(&key) {
            return existing.clone();
        }

        let mangled = mangle(name, concrete_arg_tys);
        self.instances.insert(key, mangled.clone());

        let template = self.templates.get(name).cloned().unwrap();

        let mut subst = HashMap::new();
        for (g, c) in template.node.param_types.iter().zip(concrete_arg_tys) {
            unify_one(g, c, &mut subst);
        }

        let mono_ret = to_mono_ty(&template.node.ret_ty, &subst);
        let mono_params: Vec<MonoTy> = concrete_arg_tys
            .iter()
            .map(|t| to_mono_ty(t, &subst))
            .collect();
        let mono_body = self.rewrite_expr(template.node.body.clone(), &subst);

        self.generated.push(
            MonoStmt::Function(MonoFunction {
                name: mangled.clone().at(template.loc),
                body: mono_body,
                param_types: mono_params,
                ret_ty: mono_ret,
            })
            .at(template.loc),
        );

        mangled
    }
}

fn resolve_ty(ty: &Ty, subst: &HashMap<TyVar, Ty>) -> Ty {
    match ty.chase() {
        Ty::Var(n) => subst
            .get(&n)
            .map_or_else(|| Ty::Var(n), |concrete| resolve_ty(concrete, subst)),
        Ty::Arrow { param, ret } => Ty::Arrow {
            param: Box::new(resolve_ty(&param, subst)),
            ret: Box::new(resolve_ty(&ret, subst)),
        },
        Ty::Action { ret } => Ty::Action {
            ret: Box::new(resolve_ty(&ret, subst)),
        },
        Ty::List { elements } => Ty::List {
            elements: Box::new(resolve_ty(&elements, subst)),
        },
        other => other,
    }
}

fn to_mono_ty(ty: &Ty, subst: &HashMap<TyVar, Ty>) -> MonoTy {
    match ty.chase() {
        Ty::Var(n) => subst.get(&n).map_or_else(
            || todo!("return-only generics"),
            |concrete| to_mono_ty(concrete, subst),
        ),
        Ty::Bool => MonoTy::Bool,
        Ty::Int => MonoTy::Int,
        Ty::Float => MonoTy::Float,
        Ty::Str => MonoTy::Str,
        Ty::Unit => MonoTy::Unit,
        Ty::Module { .. } => unreachable!(),
        Ty::Arrow { param, ret } => MonoTy::Arrow {
            param: Box::new(to_mono_ty(&param, subst)),
            ret: Box::new(to_mono_ty(&ret, subst)),
        },
        Ty::Action { ret } => MonoTy::Action {
            ret: Box::new(to_mono_ty(&ret, subst)),
        },
        Ty::List { elements } => MonoTy::List {
            elements: Box::new(to_mono_ty(&elements, subst)),
        },
    }
}

fn contains_var(ty: &Ty) -> bool {
    match ty {
        Ty::Var(_) => true,
        Ty::Arrow { param, ret } => contains_var(param) || contains_var(ret),
        Ty::Action { ret } => contains_var(ret),
        Ty::List { elements } => contains_var(elements),
        Ty::Bool | Ty::Float | Ty::Int | Ty::Str | Ty::Unit | Ty::Module { .. } => false,
    }
}

fn unify_one(generic: &Ty, concrete: &Ty, subst: &mut HashMap<TyVar, Ty>) {
    let concrete = &concrete.chase();
    match &generic.chase() {
        Ty::Arrow {
            param: g_arg,
            ret: g_ret,
        } => {
            if let Ty::Arrow {
                param: c_arg,
                ret: c_ret,
            } = concrete
            {
                unify_one(g_arg, c_arg, subst);
                unify_one(g_ret, c_ret, subst);
            }
        }
        Ty::Action { ret: g } => {
            if let Ty::Action { ret: c } = concrete {
                unify_one(g, c, subst);
            }
        }
        Ty::List { elements: g } => {
            if let Ty::List { elements: c } = concrete {
                unify_one(g, c, subst);
            }
        }
        Ty::Var(n) => {
            subst.entry(n.clone()).or_insert_with(|| concrete.clone());
        }
        _ => {}
    }
}

fn mangle(name: &str, arg_tys: &[Ty]) -> String {
    let parts: Vec<String> = arg_tys.iter().map(mangle_ty).collect();
    format!("{name}${}", parts.join("_"))
}

fn mangle_ty(ty: &Ty) -> String {
    match ty {
        Ty::Bool => "Bool".to_string(),
        Ty::Float => "Float".to_string(),
        Ty::Int => "Int".to_string(),
        Ty::Str => "Str".to_string(),
        Ty::Unit => "Unit".to_string(),
        Ty::Arrow { param: arg, ret } => format!("Fn_{}_{}", mangle_ty(arg), mangle_ty(ret)),
        Ty::Action { ret } => format!("Action_{}", mangle_ty(ret)),
        Ty::List { elements } => format!("List_{}", mangle_ty(elements)),
        Ty::Module { path } => format!("Module_{path:?}"),
        Ty::Var(_) => "a generic type".to_string(),
    }
}
