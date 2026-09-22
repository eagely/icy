mod cir_expr;
mod cir_stmt;

pub use cir_expr::{CirExpr, CirExprKind};
pub use cir_stmt::{CirFunction, CirStmt};

use crate::{
    checker::{TypedClause, TypedExpr, TypedExprKind, TypedFunction, TypedStmt},
    ice,
    model::{BinOp, Lit, Loc, Located, LocatedExt as _, Pat, Ty, UnaryOp},
};

pub fn lower(stmts: Vec<Located<TypedStmt>>) -> Vec<Located<CirStmt>> {
    lower_stmts(stmts)
}

fn lower_stmts(stmts: Vec<Located<TypedStmt>>) -> Vec<Located<CirStmt>> {
    stmts.into_iter().map(lower_stmt).collect()
}

fn lower_stmt(stmt: Located<TypedStmt>) -> Located<CirStmt> {
    match stmt.node {
        TypedStmt::Function(TypedFunction { name, clauses, ty }) => {
            CirStmt::Function(lower_function(name, clauses, ty))
        }
        TypedStmt::Expr(expr) => CirStmt::Expr(lower_expr(expr.at(stmt.loc)).node),
        TypedStmt::Block(stmts) => CirStmt::Block(lower_stmts(stmts)),
    }
    .at(stmt.loc)
}

fn lower_function(name: Located<String>, clauses: Vec<TypedClause>, ty: Ty) -> CirFunction {
    // clauses are guaranteed to be the same length by the checker
    let arity = clauses[0].patterns.len();
    let (param_types, ret_ty) = function_types(ty, arity);

    let mut branches = Vec::with_capacity(clauses.len());
    let mut match_loc: Option<Loc> = None;

    for c in clauses {
        let (cond, body) = clause_condition(c, &param_types);
        let span = cond.loc.merge(body.loc);
        match_loc = Some(match_loc.map_or(span, |acc| acc.merge(span)));
        branches.push((cond, body));
    }

    let body = CirExpr::new(CirExprKind::ExhaustiveMatch { branches }, ret_ty.clone())
        .at(match_loc.unwrap_or(name.loc));

    CirFunction {
        name,
        body,
        param_types,
        ret_ty,
    }
}

fn lower_expr(expr: Located<TypedExpr>) -> Located<CirExpr> {
    let Located {
        node: TypedExpr { kind, ty },
        loc,
    } = expr;
    match kind {
        TypedExprKind::Lit(value) => lower_lit(value, ty, loc),
        TypedExprKind::Ident(name) => lower_ident(name, ty, loc),
        TypedExprKind::Unary { op, expr } => lower_unary(op, *expr, ty, loc),
        TypedExprKind::Binary { left, op, right } => lower_binary(*left, op, *right, ty, loc),
        TypedExprKind::Call { function, arg } => lower_call(*function, *arg, ty, loc),
        TypedExprKind::If {
            branches,
            otherwise,
        } => lower_if(branches, *otherwise, ty, loc),
        TypedExprKind::List { elements } => lower_list(elements, ty, loc),
        TypedExprKind::Lambda { .. } | TypedExprKind::Member { .. } => {
            todo!()
        }
    }
}

fn lower_lit(value: Lit, ty: Ty, loc: Loc) -> Located<CirExpr> {
    CirExpr::new(CirExprKind::Lit(value), ty).at(loc)
}

fn lower_ident(name: String, ty: Ty, loc: Loc) -> Located<CirExpr> {
    CirExpr::new(CirExprKind::Ident(name), ty).at(loc)
}

fn lower_unary(op: UnaryOp, expr: Located<TypedExpr>, ty: Ty, loc: Loc) -> Located<CirExpr> {
    CirExpr::new(
        CirExprKind::Unary {
            op,
            expr: Box::new(lower_expr(expr)),
        },
        ty,
    )
    .at(loc)
}

fn lower_binary(
    left: Located<TypedExpr>,
    op: BinOp,
    right: Located<TypedExpr>,
    ty: Ty,
    loc: Loc,
) -> Located<CirExpr> {
    CirExpr::new(
        CirExprKind::Binary {
            left: Box::new(lower_expr(left)),
            op,
            right: Box::new(lower_expr(right)),
        },
        ty,
    )
    .at(loc)
}

fn lower_call(
    function: Located<TypedExpr>,
    arg: Located<TypedExpr>,
    ty: Ty,
    loc: Loc,
) -> Located<CirExpr> {
    let mut args = vec![lower_expr(arg)];
    let mut cur = function;

    while let TypedExprKind::Call { function, arg } = cur.node.kind {
        args.push(lower_expr(*arg));
        cur = *function;
    }
    args.reverse();

    CirExpr::new(
        CirExprKind::Call {
            function: Box::new(lower_expr(cur)),
            args,
        },
        ty,
    )
    .at(loc)
}

fn lower_if(
    branches: Vec<(Located<TypedExpr>, Located<TypedExpr>)>,
    otherwise: Located<TypedExpr>,
    ty: Ty,
    loc: Loc,
) -> Located<CirExpr> {
    CirExpr::new(
        CirExprKind::If {
            branches: branches
                .into_iter()
                .map(|(c, b)| (lower_expr(c), lower_expr(b)))
                .collect(),
            otherwise: Box::new(lower_expr(otherwise)),
        },
        ty,
    )
    .at(loc)
}

fn lower_list(elements: Vec<Located<TypedExpr>>, ty: Ty, loc: Loc) -> Located<CirExpr> {
    CirExpr::new(
        CirExprKind::List {
            elements: elements.into_iter().map(lower_expr).collect(),
        },
        ty,
    )
    .at(loc)
}

fn clause_condition(
    clause: TypedClause,
    param_types: &[Ty],
) -> (Located<CirExpr>, Located<CirExpr>) {
    let mut conjuncts = Vec::new();
    let mut bindings = Vec::new();
    let patterns_loc = clause
        .patterns
        .first()
        .zip(clause.patterns.last())
        .map(|(first, last)| first.loc.merge(last.loc));

    for (i, p) in clause.patterns.into_iter().enumerate() {
        let scrutinee = CirExpr::new(CirExprKind::Param(i), param_types[i].clone()).at(p.loc);
        compile_pattern(p, scrutinee, &mut conjuncts, &mut bindings);
    }

    let cond = conjuncts.into_iter().reduce(and).unwrap_or_else(|| {
        CirExpr::new(CirExprKind::Lit(Lit::Bool(true)), Ty::Bool)
            .at(patterns_loc.unwrap_or(clause.body.loc))
    });

    let mut body = lower_expr(clause.body);
    for (name, value) in bindings.into_iter().rev() {
        let body_ty = body.node.ty.clone();
        let loc = value.loc.merge(body.loc);
        body = CirExpr::new(
            CirExprKind::LetIn {
                let_name: name,
                let_value: Box::new(value),
                in_body: Box::new(body),
            },
            body_ty,
        )
        .at(loc);
    }
    (cond, body)
}

fn compile_pattern(
    pat: Located<Pat>,
    scrutinee: Located<CirExpr>,
    conjuncts: &mut Vec<Located<CirExpr>>,
    bindings: &mut Vec<(Located<String>, Located<CirExpr>)>,
) {
    let loc = pat.loc;
    match pat.node {
        Pat::Any => {}
        Pat::EmptyList => {
            conjuncts.push(CirExpr::new(CirExprKind::IsNil(Box::new(scrutinee)), Ty::Bool).at(loc));
        }
        Pat::Cons { x, xs } => {
            let elem_ty = match &scrutinee.node.ty {
                Ty::List { elements } => *elements.clone(),
                other => ice!(scrutinee.loc, "expected list type, got {other:?}"),
            };
            let list_ty = scrutinee.node.ty.clone();

            let is_nil =
                CirExpr::new(CirExprKind::IsNil(Box::new(scrutinee.clone())), Ty::Bool).at(loc);
            conjuncts.push(
                CirExpr::new(
                    CirExprKind::Unary {
                        op: UnaryOp::Not,
                        expr: Box::new(is_nil),
                    },
                    Ty::Bool,
                )
                .at(loc),
            );

            let head_expr =
                CirExpr::new(CirExprKind::Head(Box::new(scrutinee.clone())), elem_ty).at(loc);
            let tail_expr = CirExpr::new(CirExprKind::Tail(Box::new(scrutinee)), list_ty).at(loc);

            compile_pattern(*x, head_expr, conjuncts, bindings);
            compile_pattern(*xs, tail_expr, conjuncts, bindings);
        }
        Pat::Group { patterns } => {
            // bindings are guaranteed to have the same name and type by the checker, currently that
            // also means they have the same value
            let mut first_bindings = None;

            let conds: Vec<_> = patterns
                .into_iter()
                .map(|alt| {
                    let mut sub_conjuncts = Vec::new();
                    let mut sub_bindings = Vec::new();
                    compile_pattern(
                        alt,
                        scrutinee.clone(),
                        &mut sub_conjuncts,
                        &mut sub_bindings,
                    );

                    if first_bindings.is_none() {
                        first_bindings = Some(sub_bindings);
                    }

                    sub_conjuncts
                })
                .collect();

            conjuncts.push(or_all(
                conds.into_iter().map(|cs| and_all(cs, loc)).collect(),
                loc,
            ));

            if let Some(f_b) = first_bindings {
                bindings.extend(f_b);
            }
        }
        Pat::Lit(value) => {
            let ty = scrutinee.node.ty.clone();
            conjuncts.push(conjunct(scrutinee, lower_lit(value, ty, loc)));
        }
        Pat::Param(name) => bindings.push((name.at(loc), scrutinee)),
    }
}

fn function_types(ty: Ty, arity: usize) -> (Vec<Ty>, Ty) {
    let mut param_types = Vec::with_capacity(arity);
    let mut cur = ty;
    for _ in 0..arity {
        match cur {
            Ty::Arrow { param, ret } => {
                param_types.push(*param);
                cur = *ret;
            }
            other => panic!("internal error: arity {arity} exceeds arrow chain in {other:?}"),
        }
    }
    (param_types, cur)
}

fn conjunct(left: Located<CirExpr>, right: Located<CirExpr>) -> Located<CirExpr> {
    let loc = left.loc.merge(right.loc);
    CirExpr::new(
        CirExprKind::Binary {
            left: Box::new(left),
            op: BinOp::Eq,
            right: Box::new(right),
        },
        Ty::Bool,
    )
    .at(loc)
}

fn and(left: Located<CirExpr>, right: Located<CirExpr>) -> Located<CirExpr> {
    let loc = left.loc.merge(right.loc);
    CirExpr::new(
        CirExprKind::Binary {
            left: Box::new(left),
            op: BinOp::And,
            right: Box::new(right),
        },
        Ty::Bool,
    )
    .at(loc)
}

fn and_all(cs: Vec<Located<CirExpr>>, loc: Loc) -> Located<CirExpr> {
    cs.into_iter()
        .reduce(|a, b| {
            let merged = a.loc.merge(b.loc);
            CirExpr::new(
                CirExprKind::Binary {
                    left: Box::new(a),
                    op: BinOp::And,
                    right: Box::new(b),
                },
                Ty::Bool,
            )
            .at(merged)
        })
        .unwrap_or_else(|| CirExpr::new(CirExprKind::Lit(Lit::Bool(true)), Ty::Bool).at(loc))
}

fn or_all(cs: Vec<Located<CirExpr>>, loc: Loc) -> Located<CirExpr> {
    cs.into_iter()
        .reduce(|a, b| {
            let merged = a.loc.merge(b.loc);
            CirExpr::new(
                CirExprKind::Binary {
                    left: Box::new(a),
                    op: BinOp::Or,
                    right: Box::new(b),
                },
                Ty::Bool,
            )
            .at(merged)
        })
        .unwrap_or_else(|| CirExpr::new(CirExprKind::Lit(Lit::Bool(false)), Ty::Bool).at(loc))
}
