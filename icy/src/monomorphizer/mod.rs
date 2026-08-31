use crate::model::{
    Located, LocatedExt as _, Ty, TypedClause, TypedExpr, TypedExprKind, ty::TyVar,
    typed_stmt::TypedStmt,
};
use std::collections::HashMap;

pub fn monomorphize(program: Vec<Located<TypedStmt>>) -> Vec<Located<TypedStmt>> {
    let mut mono = Monomorphizer::new();
    mono.run(program)
}

struct Template {
    clauses: Vec<TypedClause>,
    ty: Ty,
}

struct Monomorphizer {
    templates: HashMap<String, Located<Template>>,
    instances: HashMap<(String, Vec<Ty>), String>,
    generated: Vec<Located<TypedStmt>>,
}

impl Monomorphizer {
    fn new() -> Self {
        Self {
            templates: HashMap::new(),
            instances: HashMap::new(),
            generated: Vec::new(),
        }
    }

    fn run(&mut self, program: Vec<Located<TypedStmt>>) -> Vec<Located<TypedStmt>> {
        let mut concrete: Vec<Located<TypedStmt>> = Vec::new();
        for stmt in program {
            let is_generic_fn = matches!(
                &stmt.node,
                TypedStmt::FunctionDefinition { ty, .. } if contains_var(ty)
            );

            if is_generic_fn {
                if let TypedStmt::FunctionDefinition { name, clauses, ty } = stmt.node {
                    self.templates
                        .insert(name.node, Template { clauses, ty }.at(stmt.loc));
                }
            } else {
                concrete.push(stmt);
            }
        }

        for stmt in &mut concrete {
            self.rewrite_stmt(stmt);
        }

        let mut out = std::mem::take(&mut self.generated);
        out.extend(concrete);
        out
    }

    fn rewrite_stmt(&mut self, stmt: &mut Located<TypedStmt>) {
        match &mut stmt.node {
            TypedStmt::VariableDefinition { body, .. } => self.rewrite_expr(body),
            TypedStmt::Expr { expr } => self.rewrite_expr(expr),
            TypedStmt::FunctionDefinition { clauses, .. } => {
                for clause in clauses {
                    self.rewrite_expr(&mut clause.body);
                }
            }
            TypedStmt::Impure { stmts } => {
                for s in stmts {
                    self.rewrite_stmt(s);
                }
            }
            TypedStmt::Use { .. } => {}
        }
    }

    fn rewrite_expr(&mut self, expr: &mut Located<TypedExpr>) {
        match &mut expr.node.kind {
            TypedExprKind::Lit { .. } | TypedExprKind::Ident { .. } => {}

            TypedExprKind::Unary { expr: operand, .. } => self.rewrite_expr(operand),

            TypedExprKind::Binary { left, right, .. } => {
                self.rewrite_expr(left);
                self.rewrite_expr(right);
            }

            TypedExprKind::If {
                branches,
                otherwise,
            } => {
                for (cond, then_branch) in branches {
                    self.rewrite_expr(cond);
                    self.rewrite_expr(then_branch);
                }
                self.rewrite_expr(otherwise);
            }

            TypedExprKind::Call { .. } => self.rewrite_call(expr),

            TypedExprKind::Lambda { .. }
            | TypedExprKind::List { .. }
            | TypedExprKind::Member { .. } => {
                todo!()
            }
        }
    }

    fn rewrite_call(&mut self, expr: &mut Located<TypedExpr>) {
        {
            let mut cur = &mut *expr;
            loop {
                match &mut cur.node.kind {
                    TypedExprKind::Call { function, arg } => {
                        self.rewrite_expr(arg);
                        cur = function;
                    }
                    _ => break,
                }
            }
        }

        let Some((name, concrete_arg_tys)) = uncurry(expr) else {
            return;
        };

        if !self.templates.contains_key(&name) {
            return;
        }

        let mangled = self.instantiate(&name, &concrete_arg_tys);

        let mut cur = expr;
        loop {
            match &mut cur.node.kind {
                TypedExprKind::Call { function, .. } => cur = function,
                TypedExprKind::Ident { name } => {
                    name.node = mangled;
                    break;
                }
                _ => unreachable!("collect_call_chain confirmed this chain bottoms out at Ident"),
            }
        }
    }

    fn instantiate(&mut self, name: &str, concrete_arg_tys: &[Ty]) -> String {
        let key = (name.to_string(), concrete_arg_tys.to_vec());
        if let Some(existing) = self.instances.get(&key) {
            return existing.clone();
        }

        let mangled = mangle(name, concrete_arg_tys);
        self.instances.insert(key, mangled.clone());

        let template = self
            .templates
            .get(name)
            .unwrap_or_else(|| panic!("instantiate called for unknown template '{name}'"));

        let mut subst = HashMap::new();
        unify_arg_tys(&template.node.ty, concrete_arg_tys, &mut subst);
        let ret_ty = fn_ret_type(&template.node.ty, concrete_arg_tys.len());
        let concrete_ret_ty = apply_subst(&ret_ty, &subst);
        let concrete_fn_ty = curry(concrete_arg_tys, &concrete_ret_ty);

        let clauses: Vec<TypedClause> = template
            .node
            .clauses
            .clone()
            .into_iter()
            .map(|mut clause| {
                apply_subst_expr(&mut clause.body, &subst);
                clause
            })
            .collect();

        let mut new_stmt = Located {
            node: TypedStmt::FunctionDefinition {
                name: Located {
                    node: mangled.clone(),
                    loc: template.loc.clone(),
                },
                clauses,
                ty: concrete_fn_ty,
            },
            loc: template.loc.clone(),
        };

        self.rewrite_stmt(&mut new_stmt);
        self.generated.push(new_stmt);
        mangled
    }
}

fn curry(arg_tys: &[Ty], ret_ty: &Ty) -> Ty {
    arg_tys
        .iter()
        .rev()
        .fold(ret_ty.clone(), |acc, arg| Ty::Arrow {
            param: Box::new(arg.clone()),
            ret: Box::new(acc),
        })
}

fn uncurry(expr: &Located<TypedExpr>) -> Option<(String, Vec<Ty>)> {
    let mut args = Vec::new();
    let mut cur = expr;
    loop {
        match &cur.node.kind {
            TypedExprKind::Call { function, arg } => {
                args.push(arg.node.ty.chase());
                cur = function;
            }
            TypedExprKind::Ident { name } => {
                args.reverse();
                return Some((name.node.clone(), args));
            }
            _ => return None,
        }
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

fn fn_ret_type(ty: &Ty, arity: usize) -> Ty {
    let mut cur = ty;
    for _ in 0..arity {
        match cur {
            Ty::Arrow { param: _, ret } => cur = ret,
            _ => panic!("arity mismatch while instantiating generic function"),
        }
    }
    cur.clone()
}

/// Walks the generic arrow chain alongside the concrete argument types,
/// recording `Var(n) -> concrete` for every type variable encountered.
fn unify_arg_tys(generic_ty: &Ty, concrete_arg_tys: &[Ty], subst: &mut HashMap<TyVar, Ty>) {
    let mut cur = generic_ty;
    for concrete in concrete_arg_tys {
        match cur {
            Ty::Arrow { param, ret } => {
                unify_one(param, concrete, subst);
                cur = ret;
            }
            _ => panic!("arity mismatch while unifying generic function type"),
        }
    }
}

fn unify_one(generic: &Ty, concrete: &Ty, subst: &mut HashMap<TyVar, Ty>) {
    let generic = &generic.chase();
    let concrete = &concrete.chase();
    match generic {
        Ty::Var(n) => {
            subst.entry(n.clone()).or_insert_with(|| concrete.clone());
        }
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
        _ => {}
    }
}

fn apply_subst(ty: &Ty, subst: &HashMap<TyVar, Ty>) -> Ty {
    match &ty.chase() {
        Ty::Var(n) => subst.get(n).cloned().unwrap_or_else(|| {
            panic!(
                "type var {n} unresolved after unification — likely a return-only generic (e.g. `nil : List a`), which can't be resolved from argument types alone"
            )
        }),
        Ty::Arrow{param:arg, ret} => Ty::Arrow{
            param:Box::new(apply_subst(arg, subst)),
            ret:Box::new(apply_subst(ret, subst)),
        },
        Ty::Action { ret } => Ty::Action { ret: Box::new(apply_subst(ret, subst)) },
        Ty::List { elements } => Ty::List { elements: Box::new(apply_subst(elements, subst)) },
        other => other.clone(),
    }
}

fn apply_subst_expr(expr: &mut Located<TypedExpr>, subst: &HashMap<TyVar, Ty>) {
    expr.node.ty = apply_subst(&expr.node.ty, subst);
    match &mut expr.node.kind {
        TypedExprKind::Lit { .. } | TypedExprKind::Ident { .. } => {}
        TypedExprKind::Unary { expr: operand, .. } => apply_subst_expr(operand, subst),
        TypedExprKind::Binary { left, right, .. } => {
            apply_subst_expr(left, subst);
            apply_subst_expr(right, subst);
        }
        TypedExprKind::If {
            branches,
            otherwise,
        } => {
            for (cond, then_branch) in branches {
                apply_subst_expr(cond, subst);
                apply_subst_expr(then_branch, subst);
            }
            apply_subst_expr(otherwise, subst);
        }
        TypedExprKind::Call { function, arg } => {
            apply_subst_expr(function, subst);
            apply_subst_expr(arg, subst);
        }
        TypedExprKind::Lambda { .. }
        | TypedExprKind::List { .. }
        | TypedExprKind::Member { .. } => {}
    }
}

fn mangle(name: &str, arg_tys: &[Ty]) -> String {
    let parts: Vec<String> = arg_tys.iter().map(mangle_ty).collect();
    format!("{name}${}", parts.join("_"))
}

fn mangle_ty(ty: &Ty) -> String {
    match ty {
        Ty::Int => "Int".to_string(),
        Ty::Bool => "Bool".to_string(),
        Ty::Float => "Float".to_string(),
        Ty::Var(n) => format!("Var{n}"), // shouldn't appear once concrete
        Ty::Arrow { param: arg, ret } => format!("Fn_{}_{}", mangle_ty(arg), mangle_ty(ret)),
        Ty::Action { ret } => format!("Action_{}", mangle_ty(ret)),
        Ty::List { elements } => format!("List_{}", mangle_ty(elements)),
        _ => "Ty".to_string(),
    }
}
