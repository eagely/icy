mod cir_expr;
mod cir_stmt;
mod print;

pub use cir_expr::{CirExpr, CirExprKind};
pub use cir_stmt::{CirFunction, CirStmt};
pub use print::Pretty;

use crate::{
    checker::{GenericSignature, TypedClause, TypedExpr, TypedExprKind, TypedFunction, TypedStmt},
    ice,
    model::{BinOp, Lit, Loc, Located, LocatedExt as _, Pat, Type, UnaryOp},
    resolver::SymbolId,
};
use oxc_index::IndexVec;
use std::collections::BTreeMap;

pub fn lower(
    stmts: Vec<Located<TypedStmt>>,
    symbols: &IndexVec<SymbolId, Located<String>>,
) -> Vec<Located<CirStmt>> {
    let cir = Cir::new(symbols);
    cir.lower_stmts(stmts)
}

struct Cir<'a> {
    symbols: &'a IndexVec<SymbolId, Located<String>>,
}

impl<'sym> Cir<'sym> {
    pub const fn new(symbols: &'sym IndexVec<SymbolId, Located<String>>) -> Self {
        Self { symbols }
    }
    fn name(&self, sym: SymbolId) -> &str {
        &self.symbols[sym].node
    }

    fn lower_stmts(&self, stmts: Vec<Located<TypedStmt>>) -> Vec<Located<CirStmt>> {
        stmts.into_iter().map(|s| self.lower_stmt(s)).collect()
    }

    fn lower_stmt(&self, stmt: Located<TypedStmt>) -> Located<CirStmt> {
        match stmt.node {
            TypedStmt::Function(TypedFunction { sym, clauses, ty }) => {
                CirStmt::Function(self.lower_function(sym, clauses, ty, stmt.loc))
            }
            TypedStmt::Expr(expr) => CirStmt::Expr(self.lower_expr(expr.at(stmt.loc)).node),
            TypedStmt::Block(stmts) => CirStmt::Block(self.lower_stmts(stmts)),
        }
        .at(stmt.loc)
    }

    fn lower_function(
        &self,
        sym: SymbolId,
        clauses: Vec<TypedClause>,
        ty: Type,
        loc: Loc,
    ) -> CirFunction {
        let arity = clauses[0].patterns.len();
        let (params, ret) = self.function_types(sym, ty, arity, loc);

        let mut branches = Vec::with_capacity(clauses.len());
        let mut match_loc: Option<Loc> = None;

        for c in clauses {
            let (cond, body) = self.clause_condition(c, &params);
            let span = cond.loc.merge(body.loc);
            match_loc = Some(match_loc.map_or(span, |acc| acc.merge(span)));
            branches.push((cond, body));
        }

        let body = CirExpr::new(CirExprKind::ExhaustiveMatch { branches }, ret.clone())
            .at(match_loc.unwrap_or(loc));

        CirFunction {
            sym,
            body,
            sig: GenericSignature { params, ret },
        }
    }

    fn lower_expr(&self, expr: Located<TypedExpr>) -> Located<CirExpr> {
        let Located {
            node: TypedExpr { kind, ty },
            loc,
        } = expr;
        match kind {
            TypedExprKind::Lit(value) => lower_lit(value, ty, loc),
            TypedExprKind::Ident(sym) => lower_ident(sym, ty, loc),
            TypedExprKind::Unary { op, expr } => self.lower_unary(op, *expr, ty, loc),
            TypedExprKind::Binary { left, op, right } => {
                self.lower_binary(*left, op, *right, ty, loc)
            }
            TypedExprKind::Call { function, arg } => self.lower_call(*function, *arg, ty, loc),
            TypedExprKind::If {
                branches,
                otherwise,
            } => self.lower_if(branches, *otherwise, ty, loc),
            TypedExprKind::List { elements } => self.lower_list(elements, ty, loc),
            TypedExprKind::StructLit { fields } => CirExpr::new(
                CirExprKind::StructLit {
                    fields: fields.into_iter().map(|f| self.lower_expr(f)).collect(),
                },
                ty,
            )
            .at(loc),
            TypedExprKind::Ctor { tag } => CirExpr::new(CirExprKind::Ctor { tag }, ty).at(loc),
            TypedExprKind::Field { object, index } => CirExpr::new(
                CirExprKind::Field {
                    object: Box::new(self.lower_expr(*object)),
                    index,
                },
                ty,
            )
            .at(loc),
            TypedExprKind::Block { stmts, result } => self.lower_block(stmts, *result, ty, loc),
            TypedExprKind::Lambda { pattern, body } => self.lower_lambda(pattern, *body, ty, loc),
        }
    }

    fn lower_unary(
        &self,
        op: UnaryOp,
        expr: Located<TypedExpr>,
        ty: Type,
        loc: Loc,
    ) -> Located<CirExpr> {
        CirExpr::new(
            CirExprKind::Unary {
                op,
                expr: Box::new(self.lower_expr(expr)),
            },
            ty,
        )
        .at(loc)
    }

    fn lower_binary(
        &self,
        left: Located<TypedExpr>,
        op: BinOp,
        right: Located<TypedExpr>,
        ty: Type,
        loc: Loc,
    ) -> Located<CirExpr> {
        CirExpr::new(
            CirExprKind::Binary {
                left: Box::new(self.lower_expr(left)),
                op,
                right: Box::new(self.lower_expr(right)),
            },
            ty,
        )
        .at(loc)
    }

    fn lower_call(
        &self,
        function: Located<TypedExpr>,
        arg: Located<TypedExpr>,
        ty: Type,
        loc: Loc,
    ) -> Located<CirExpr> {
        let mut args = vec![self.lower_expr(arg)];
        let mut cur = function;

        while let TypedExprKind::Call { function, arg } = cur.node.kind {
            args.push(self.lower_expr(*arg));
            cur = *function;
        }
        args.reverse();

        CirExpr::new(
            CirExprKind::Call {
                function: Box::new(self.lower_expr(cur)),
                args,
            },
            ty,
        )
        .at(loc)
    }

    fn lower_if(
        &self,
        branches: Vec<(Located<TypedExpr>, Located<TypedExpr>)>,
        otherwise: Located<TypedExpr>,
        ty: Type,
        loc: Loc,
    ) -> Located<CirExpr> {
        CirExpr::new(
            CirExprKind::If {
                branches: branches
                    .into_iter()
                    .map(|(c, b)| (self.lower_expr(c), self.lower_expr(b)))
                    .collect(),
                otherwise: Box::new(self.lower_expr(otherwise)),
            },
            ty,
        )
        .at(loc)
    }

    fn lower_list(
        &self,
        elements: Vec<Located<TypedExpr>>,
        ty: Type,
        loc: Loc,
    ) -> Located<CirExpr> {
        CirExpr::new(
            CirExprKind::List {
                elements: elements.into_iter().map(|e| self.lower_expr(e)).collect(),
            },
            ty,
        )
        .at(loc)
    }

    fn lower_block(
        &self,
        stmts: Vec<Located<TypedStmt>>,
        result: Located<TypedExpr>,
        ty: Type,
        loc: Loc,
    ) -> Located<CirExpr> {
        CirExpr::new(
            CirExprKind::Block {
                stmts: self.lower_stmts(stmts),
                result: Box::new(self.lower_expr(result)),
            },
            ty,
        )
        .at(loc)
    }

    fn lower_lambda(
        &self,
        pattern: Located<Pat>,
        body: Located<TypedExpr>,
        ty: Type,
        loc: Loc,
    ) -> Located<CirExpr> {
        CirExpr::new(
            CirExprKind::Lambda {
                pattern,
                body: Box::new(self.lower_expr(body)),
            },
            ty,
        )
        .at(loc)
    }

    fn clause_condition(
        &self,
        clause: TypedClause,
        param_types: &[Type],
    ) -> (Located<CirExpr>, Located<CirExpr>) {
        let mut conjuncts = Vec::new();
        let mut bindings: Vec<(SymbolId, Located<CirExpr>)> = Vec::new();
        let patterns_loc = clause
            .patterns
            .first()
            .zip(clause.patterns.last())
            .map(|(first, last)| first.loc.merge(last.loc));

        for (i, p) in clause.patterns.into_iter().enumerate() {
            let scrutinee = CirExpr::new(CirExprKind::Param(i), param_types[i].clone()).at(p.loc);
            Self::compile_pattern(p, scrutinee, &mut conjuncts, &mut bindings);
        }

        let cond_loc = patterns_loc.unwrap_or(clause.body.loc);
        let cond = and_all(conjuncts, cond_loc);

        let mut body = self.lower_expr(clause.body);
        for (sym, value) in bindings.into_iter().rev() {
            let body_type = body.node.ty.clone();
            let loc = value.loc.merge(body.loc);
            body = CirExpr::new(
                CirExprKind::LetIn {
                    let_sym: sym,
                    let_value: Box::new(value),
                    in_body: Box::new(body),
                },
                body_type,
            )
            .at(loc);
        }
        (cond, body)
    }

    fn compile_pattern(
        pat: Located<Pat>,
        scrutinee: Located<CirExpr>,
        conjuncts: &mut Vec<Located<CirExpr>>,
        bindings: &mut Vec<(SymbolId, Located<CirExpr>)>,
    ) {
        let loc = pat.loc;
        match pat.node {
            Pat::Any => {}
            Pat::EmptyList => {
                conjuncts.push(
                    CirExpr::new(CirExprKind::IsNil(Box::new(scrutinee)), Type::Bool).at(loc),
                );
            }
            Pat::Cons { x, xs } => {
                let elem_type = match &scrutinee.node.ty {
                    Type::List { elements } => *elements.clone(),
                    other => ice!(scrutinee.loc, "expected list type, got {other:?}"),
                };
                let list_type = scrutinee.node.ty.clone();

                let is_nil =
                    CirExpr::new(CirExprKind::IsNil(Box::new(scrutinee.clone())), Type::Bool)
                        .at(loc);
                conjuncts.push(
                    CirExpr::new(
                        CirExprKind::Unary {
                            op: UnaryOp::Not,
                            expr: Box::new(is_nil),
                        },
                        Type::Bool,
                    )
                    .at(loc),
                );

                let head_expr =
                    CirExpr::new(CirExprKind::Head(Box::new(scrutinee.clone())), elem_type).at(loc);
                let tail_expr =
                    CirExpr::new(CirExprKind::Tail(Box::new(scrutinee)), list_type).at(loc);

                Self::compile_pattern(*x, head_expr, conjuncts, bindings);
                Self::compile_pattern(*xs, tail_expr, conjuncts, bindings);
            }
            Pat::Group { patterns } => {
                let mut conds = Vec::new();
                let mut matches: BTreeMap<_, Vec<_>> = BTreeMap::new();

                for alt in patterns {
                    let mut sub_conjuncts = Vec::new();
                    let mut sub_bindings = Vec::new();
                    Self::compile_pattern(
                        alt,
                        scrutinee.clone(),
                        &mut sub_conjuncts,
                        &mut sub_bindings,
                    );

                    let cond = and_all(sub_conjuncts, loc);
                    for (sym, value) in sub_bindings {
                        matches.entry(sym).or_default().push((cond.clone(), value));
                    }
                    conds.push(cond);
                }

                conjuncts.push(or_all(conds, loc));
                for (sym, branches) in matches {
                    let ty = branches[0].1.node.ty.clone();
                    let value = CirExpr::new(CirExprKind::ExhaustiveMatch { branches }, ty).at(loc);
                    bindings.push((sym, value));
                }
            }
            Pat::Lit(value) => {
                let ty = scrutinee.node.ty.clone();
                conjuncts.push(conjunct(scrutinee, lower_lit(value, ty, loc)));
            }
            Pat::Ctor { tag, .. } => {
                conjuncts.push(
                    CirExpr::new(
                        CirExprKind::IsTag {
                            expr: Box::new(scrutinee),
                            tag,
                        },
                        Type::Bool,
                    )
                    .at(loc),
                );
            }
            Pat::Param(sym) => bindings.push((sym, scrutinee)),
        }
    }

    fn function_types(&self, sym: SymbolId, ty: Type, arity: usize, loc: Loc) -> (Vec<Type>, Type) {
        let mut param_types = Vec::with_capacity(arity);
        let mut cur = ty;
        for _ in 0..arity {
            match cur {
                Type::Arrow { param, ret } => {
                    param_types.push(*param);
                    cur = *ret;
                }
                other => ice!(
                    loc,
                    "`{}`: arity {arity} exceeds arrow chain in {other:?}",
                    self.name(sym)
                ),
            }
        }
        (param_types, cur)
    }
}

fn lower_lit(value: Lit, ty: Type, loc: Loc) -> Located<CirExpr> {
    CirExpr::new(CirExprKind::Lit(value), ty).at(loc)
}

fn lower_ident(sym: SymbolId, ty: Type, loc: Loc) -> Located<CirExpr> {
    CirExpr::new(CirExprKind::Ident(sym), ty).at(loc)
}

fn conjunct(left: Located<CirExpr>, right: Located<CirExpr>) -> Located<CirExpr> {
    let loc = left.loc.merge(right.loc);
    CirExpr::new(
        CirExprKind::Binary {
            left: Box::new(left),
            op: BinOp::Eq,
            right: Box::new(right),
        },
        Type::Bool,
    )
    .at(loc)
}

fn bool_lit(value: bool, loc: Loc) -> Located<CirExpr> {
    CirExpr::new(CirExprKind::Lit(Lit::Bool(value)), Type::Bool).at(loc)
}

fn and_all(cs: Vec<Located<CirExpr>>, loc: Loc) -> Located<CirExpr> {
    let mut cs = cs.into_iter().rev();
    let Some(mut acc) = cs.next() else {
        return bool_lit(true, loc);
    };
    for c in cs {
        let merged = c.loc.merge(acc.loc);
        acc = CirExpr::new(
            CirExprKind::If {
                branches: vec![(c, acc)],
                otherwise: Box::new(bool_lit(false, merged)),
            },
            Type::Bool,
        )
        .at(merged);
    }
    acc
}

fn or_all(cs: Vec<Located<CirExpr>>, loc: Loc) -> Located<CirExpr> {
    let mut cs = cs.into_iter().rev();
    let Some(mut acc) = cs.next() else {
        return bool_lit(false, loc);
    };
    for c in cs {
        let merged = c.loc.merge(acc.loc);
        acc = CirExpr::new(
            CirExprKind::If {
                branches: vec![(c, bool_lit(true, merged))],
                otherwise: Box::new(acc),
            },
            Type::Bool,
        )
        .at(merged);
    }
    acc
}
