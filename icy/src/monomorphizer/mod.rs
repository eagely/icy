mod concrete_signature;
mod mono_expr;
mod mono_stmt;
mod mono_ty;
mod print;

pub use concrete_signature::ConcreteSignature;
pub use mono_expr::{Instance, MonoExpr, MonoExprKind};
pub use mono_stmt::{MonoFunction, MonoStmt};
pub use mono_ty::MonoTy;
pub use print::Pretty;

use crate::{
    checker::GenericSignature,
    cir::{CirExpr, CirExprKind, CirFunction, CirStmt},
    model::{Located, LocatedExt as _, Ty, TyVar},
    resolver::SymbolId,
};
use index_vec::IndexVec;
use std::collections::{HashMap, HashSet};

pub fn monomorphize<'t>(
    stmts: Vec<Located<CirStmt>>,
    symbols: &'t IndexVec<SymbolId, Located<String>>,
) -> Vec<Located<MonoStmt>> {
    let (templates, concrete) = split_templates(stmts);
    Monomorphizer::new(symbols, &templates).run(concrete)
}

struct Monomorphizer<'t> {
    symbols: &'t IndexVec<SymbolId, Located<String>>,
    templates: &'t HashMap<SymbolId, Located<Template>>,
    instance_cache: HashSet<Instance>,
    generated: Vec<Located<MonoStmt>>,
}

#[derive(Debug, Clone)]
struct Template {
    sig: GenericSignature,
    body: Located<CirExpr>,
}

impl<'t> Monomorphizer<'t> {
    fn new(
        symbols: &'t IndexVec<SymbolId, Located<String>>,
        templates: &'t HashMap<SymbolId, Located<Template>>,
    ) -> Self {
        Self {
            symbols,
            templates,
            instance_cache: HashSet::new(),
            generated: Vec::new(),
        }
    }

    fn run(&mut self, concrete: Vec<Located<CirStmt>>) -> Vec<Located<MonoStmt>> {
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
        subst: &HashMap<TyVar, MonoTy>,
    ) -> Located<MonoStmt> {
        let Located { node, loc } = stmt;

        let mono = match node {
            CirStmt::Expr(expr) => MonoStmt::Expr(self.rewrite_expr(expr.at(loc), subst).node),

            CirStmt::Function(CirFunction { sym, sig, body }) => MonoStmt::Function(MonoFunction {
                sym,
                body: self.rewrite_expr(body, subst),
                sig: ConcreteSignature {
                    params: sig.params.iter().map(|t| to_mono_ty(t, subst)).collect(),
                    ret: to_mono_ty(&sig.ret, subst),
                },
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

    fn rewrite_expr(
        &mut self,
        expr: Located<CirExpr>,
        subst: &HashMap<TyVar, MonoTy>,
    ) -> Located<MonoExpr> {
        let Located { node, loc } = expr;
        let CirExpr { kind, ty } = node;

        let mono_kind = match kind {
            CirExprKind::Lit(value) => MonoExprKind::Lit(value),
            CirExprKind::Ident(sym) => match self.templates.get(&sym).cloned() {
                Some(template) => {
                    let use_ty = to_mono_ty(&ty, subst);
                    MonoExprKind::Instance(self.instantiate(sym, &template, &use_ty))
                }
                None => MonoExprKind::Ident(sym),
            },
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
            CirExprKind::Path { module, item } => MonoExprKind::Path { module, item },
            CirExprKind::LetIn {
                let_sym,
                let_value,
                in_body,
            } => MonoExprKind::LetIn {
                let_sym,
                let_value: Box::new(self.rewrite_expr(*let_value, subst)),
                in_body: Box::new(self.rewrite_expr(*in_body, subst)),
            },
            CirExprKind::ExhaustiveMatch { branches } => MonoExprKind::ExhaustiveMatch {
                branches: branches
                    .into_iter()
                    .map(|(c, b)| (self.rewrite_expr(c, subst), self.rewrite_expr(b, subst)))
                    .collect(),
            },

            CirExprKind::Call { function, args } => MonoExprKind::Call {
                function: Box::new(self.rewrite_expr(*function, subst)),
                args: args
                    .into_iter()
                    .map(|a| self.rewrite_expr(a, subst))
                    .collect(),
            },
        };

        Located {
            node: MonoExpr {
                kind: mono_kind,
                ty: to_mono_ty(&ty, subst),
            },
            loc,
        }
    }

    fn instantiate(
        &mut self,
        sym: SymbolId,
        template: &Located<Template>,
        use_ty: &MonoTy,
    ) -> Instance {
        let sig = &template.node.sig;
        let full = sig
            .params
            .iter()
            .rev()
            .fold(sig.ret.clone(), |acc, p| Ty::Arrow {
                param: Box::new(p.clone()),
                ret: Box::new(acc),
            });
        let mut subst = HashMap::new();
        unify_one(&full, use_ty, &mut subst);

        let args: Vec<_> = sig.params.iter().map(|t| to_mono_ty(t, &subst)).collect();
        let instance = Instance {
            sym,
            args: args.clone(),
        };

        if self.instance_cache.insert(instance.clone()) {
            let body = self.rewrite_expr(template.node.body.clone(), &subst);
            let ret = to_mono_ty(&template.node.sig.ret, &subst);

            self.generated.push(
                MonoStmt::Function(MonoFunction {
                    sym: instance.sym,
                    body,
                    sig: ConcreteSignature { params: args, ret },
                })
                .at(template.loc),
            );
        }
        instance
    }
}

fn split_templates(
    stmts: Vec<Located<CirStmt>>,
) -> (HashMap<SymbolId, Located<Template>>, Vec<Located<CirStmt>>) {
    let mut templates = HashMap::new();
    let concrete = stmts
        .into_iter()
        .filter_map(|stmt| match stmt.node {
            CirStmt::Function(CirFunction { sym, sig, body })
                if sig.params.iter().any(contains_var) || contains_var(&sig.ret) =>
            {
                templates.insert(sym, Template { body, sig }.at(stmt.loc));
                None
            }
            CirStmt::Block(inner) => {
                let (inner_templates, inner_concrete) = split_templates(inner);
                templates.extend(inner_templates);
                Some(CirStmt::Block(inner_concrete).at(stmt.loc))
            }
            _ => Some(stmt),
        })
        .collect();
    (templates, concrete)
}

fn to_mono_ty(ty: &Ty, subst: &HashMap<TyVar, MonoTy>) -> MonoTy {
    match ty.chase() {
        Ty::Var(n) => subst
            .get(&n)
            .cloned()
            .unwrap_or_else(|| todo!("return only generics")),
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

fn unify_one(generic: &Ty, concrete: &MonoTy, subst: &mut HashMap<TyVar, MonoTy>) {
    match (generic.chase(), concrete) {
        (Ty::Var(n), c) => match subst.get(&n) {
            Some(prev) => assert_eq!(prev, c, "conflicting bindings for {n:?}"),
            None => {
                subst.insert(n, c.clone());
            }
        },
        (Ty::Arrow { param: gp, ret: gr }, MonoTy::Arrow { param: cp, ret: cr }) => {
            unify_one(&gp, cp, subst);
            unify_one(&gr, cr, subst);
        }
        (Ty::Action { ret: g }, MonoTy::Action { ret: c }) => unify_one(&g, c, subst),
        (Ty::List { elements: g }, MonoTy::List { elements: c }) => unify_one(&g, c, subst),
        (Ty::Bool, MonoTy::Bool)
        | (Ty::Int, MonoTy::Int)
        | (Ty::Float, MonoTy::Float)
        | (Ty::Str, MonoTy::Str)
        | (Ty::Unit, MonoTy::Unit) => {}
        (g, c) => unreachable!("mono mismatch: {g:?} vs {c:?}"),
    }
}
