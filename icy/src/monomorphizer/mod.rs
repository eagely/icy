mod concrete_signature;
mod mono_expr;
mod mono_stmt;
mod mono_type;
mod print;

pub use concrete_signature::ConcreteSignature;
pub use mono_expr::{Instance, LocalKey, MonoExpr, MonoExprKind};
pub use mono_stmt::{MonoFunction, MonoLocalFunction, MonoLocalInstance, MonoStmt};
pub use mono_type::MonoType;
pub use print::Pretty;

use crate::{
    checker::GenericSignature,
    cir::{CirExpr, CirExprKind, CirFunction, CirStmt},
    diagnostics::UnwrapOrIce as _,
    intrinsics::Intrinsic,
    model::{Loc, Located, LocatedExt as _, Type, TypeVar},
    resolver::SymbolId,
};
use std::{
    collections::{HashMap, HashSet},
    mem,
};

pub fn monomorphize(
    stmts: Vec<Located<CirStmt>>,
    intrinsics: &HashMap<Intrinsic, SymbolId>,
) -> Vec<Located<MonoStmt>> {
    let (mut templates, concrete, stmts) = split_templates(stmts);
    for (&intrinsic, &sym) in intrinsics {
        let definition = intrinsic.definition(Loc::zero());
        templates.insert(
            sym,
            Template {
                sig: definition.signature,
                body: definition.body,
            }
            .at(Loc::zero()),
        );
    }
    Monomorphizer::new(&templates, &concrete).run(stmts)
}

struct Monomorphizer<'a> {
    templates: &'a HashMap<SymbolId, Located<Template>>,
    concrete: &'a HashMap<SymbolId, ConcreteSignature>,
    instance_cache: HashSet<Instance>,
    generated: Vec<Located<MonoStmt>>,
    block_stack: Vec<BlockCtx>,
    next_scope_instance: u32,
}

struct BlockCtx {
    scope_instance: u32,
    subst: HashMap<TypeVar, MonoType>,
    defs: Vec<LocalDef>,
    by_sym: HashMap<SymbolId, usize>,
}

struct LocalDef {
    sym: SymbolId,
    sig: GenericSignature,
    body: Located<CirExpr>,
    loc: Loc,
    instances: Vec<MonoLocalInstance>,
}

#[derive(Debug, Clone)]
struct Template {
    sig: GenericSignature,
    body: Located<CirExpr>,
}

impl<'a> Monomorphizer<'a> {
    fn new(
        templates: &'a HashMap<SymbolId, Located<Template>>,
        concrete: &'a HashMap<SymbolId, ConcreteSignature>,
    ) -> Self {
        Self {
            templates,
            concrete,
            instance_cache: HashSet::new(),
            generated: Vec::new(),
            block_stack: Vec::new(),
            next_scope_instance: 0,
        }
    }

    fn run(&mut self, concrete: Vec<Located<CirStmt>>) -> Vec<Located<MonoStmt>> {
        let subst = HashMap::new();
        let rewritten: Vec<Located<MonoStmt>> = concrete
            .into_iter()
            .map(|stmt| self.rewrite_stmt(stmt, &subst))
            .collect();

        let mut out = mem::take(&mut self.generated);
        out.extend(rewritten);
        out
    }

    fn rewrite_stmt(
        &mut self,
        stmt: Located<CirStmt>,
        subst: &HashMap<TypeVar, MonoType>,
    ) -> Located<MonoStmt> {
        let Located { node, loc } = stmt;

        let mono = match node {
            CirStmt::Expr(expr) => MonoStmt::Expr(self.rewrite_expr(expr.at(loc), subst).node),

            CirStmt::Function(CirFunction { sym, sig, body }) => MonoStmt::Function(MonoFunction {
                sym,
                body: self.rewrite_expr(body, subst),
                sig: ConcreteSignature {
                    params: sig.params.iter().map(|t| to_mono_type(t, subst)).collect(),
                    ret: to_mono_type(&sig.ret, subst),
                },
            }),

            CirStmt::Block(stmts) => {
                let (stmts, _) = self.rewrite_block(stmts, None, subst);
                MonoStmt::Block(stmts)
            }
        };

        Located { node: mono, loc }
    }

    fn rewrite_block(
        &mut self,
        stmts: Vec<Located<CirStmt>>,
        result: Option<Located<CirExpr>>,
        subst: &HashMap<TypeVar, MonoType>,
    ) -> (Vec<Located<MonoStmt>>, Option<Located<MonoExpr>>) {
        let scope_instance = self.next_scope_instance;
        self.next_scope_instance += 1;
        let mut ctx = BlockCtx {
            scope_instance,
            subst: subst.clone(),
            defs: Vec::new(),
            by_sym: HashMap::new(),
        };
        let mut slots: Vec<Option<usize>> = Vec::with_capacity(stmts.len());

        for stmt in &stmts {
            if let CirStmt::Function(CirFunction { sym, sig, body }) = &stmt.node {
                let index = ctx.defs.len();
                ctx.by_sym.insert(*sym, index);
                ctx.defs.push(LocalDef {
                    sym: *sym,
                    sig: sig.clone(),
                    body: body.clone(),
                    loc: stmt.loc,
                    instances: Vec::new(),
                });
                slots.push(Some(index));
            } else {
                slots.push(None);
            }
        }

        self.block_stack.push(ctx);

        let mut output = Vec::with_capacity(stmts.len());
        for stmt in stmts {
            match stmt.node {
                CirStmt::Function(_) => output.push(None),
                _ => output.push(Some(self.rewrite_stmt(stmt, subst))),
            }
        }

        let result = result.map(|result| self.rewrite_expr(result, subst));

        let ctx = self
            .block_stack
            .pop()
            .unwrap_or_ice(Loc::zero(), "block context was not pushed");

        for (slot, def_index) in slots.into_iter().enumerate() {
            let Some(def_index) = def_index else {
                continue;
            };
            let def = &ctx.defs[def_index];
            output[slot] = Some(
                MonoStmt::LocalFunction(MonoLocalFunction {
                    scope_instance,
                    sym: def.sym,
                    instances: def.instances.clone(),
                })
                .at(def.loc),
            );
        }

        (output.into_iter().flatten().collect(), result)
    }

    fn find_local(&self, sym: SymbolId) -> Option<(usize, usize)> {
        for (ctx_index, ctx) in self.block_stack.iter().enumerate().rev() {
            if let Some(&def_index) = ctx.by_sym.get(&sym) {
                return Some((ctx_index, def_index));
            }
        }
        None
    }

    fn use_local(
        &mut self,
        ctx_index: usize,
        def_index: usize,
        use_type: &MonoType,
        loc: Loc,
    ) -> MonoExprKind {
        let (scope_instance, def_sym, def_sig, def_body, ctx_subst) = {
            let ctx = &self.block_stack[ctx_index];
            let def = &ctx.defs[def_index];
            (
                ctx.scope_instance,
                def.sym,
                def.sig.clone(),
                def.body.clone(),
                ctx.subst.clone(),
            )
        };

        let params_type = def_sig.params.clone();
        let ret_type = def_sig.ret;
        let arity = params_type.len();

        let mut subst = ctx_subst;
        if arity == 0 {
            unify_one(&ret_type, use_type, &mut subst);
        } else {
            let full = params_type
                .iter()
                .rev()
                .fold(ret_type.clone(), |acc, param| Type::Arrow {
                    param: Box::new(param.clone()),
                    ret: Box::new(acc),
                });
            unify_one(&full, use_type, &mut subst);
        }

        let sig = ConcreteSignature {
            params: params_type
                .iter()
                .map(|ty| to_mono_type(ty, &subst))
                .collect(),
            ret: to_mono_type(&ret_type, &subst),
        };

        let existing = self.block_stack[ctx_index].defs[def_index]
            .instances
            .iter()
            .position(|instance| instance.sig == sig);

        let instance = if let Some(instance) = existing {
            instance
        } else {
            let instance = self.block_stack[ctx_index].defs[def_index].instances.len();
            self.block_stack[ctx_index].defs[def_index]
                .instances
                .push(MonoLocalInstance {
                    sig,
                    body: MonoExpr {
                        kind: MonoExprKind::Lit(crate::model::Lit::Unit),
                        ty: MonoType::Unit,
                    }
                    .at(loc),
                });

            let body = self.rewrite_expr(def_body, &subst);
            self.block_stack[ctx_index].defs[def_index].instances[instance].body = body;
            instance
        };

        let key = LocalKey {
            sym: def_sym,
            scope_instance,
            specialization: u32::try_from(instance).unwrap_or_ice(loc, "too many local instances"),
        };

        MonoExprKind::LocalRef(key)
    }

    fn rewrite_expr(
        &mut self,
        expr: Located<CirExpr>,
        subst: &HashMap<TypeVar, MonoType>,
    ) -> Located<MonoExpr> {
        let Located { node, loc } = expr;
        let CirExpr { kind, ty } = node;

        let mono_kind = match kind {
            CirExprKind::Lit(value) => MonoExprKind::Lit(value),
            CirExprKind::Ident(sym) => {
                if let Some((ctx_index, def_index)) = self.find_local(sym) {
                    let use_type = to_mono_type(&ty, subst);
                    self.use_local(ctx_index, def_index, &use_type, loc)
                } else if let Some(template) = self.templates.get(&sym).cloned() {
                    let use_type = to_mono_type(&ty, subst);
                    MonoExprKind::Instance(self.instantiate(sym, &template, &use_type))
                } else if let Some(sig) = self.concrete.get(&sym) {
                    MonoExprKind::Instance(Instance {
                        sym,
                        args: sig.params.clone(),
                        ret: sig.ret.clone(),
                    })
                } else {
                    MonoExprKind::Ident(sym)
                }
            }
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
            CirExprKind::StructLit { fields } => MonoExprKind::StructLit {
                fields: fields
                    .into_iter()
                    .map(|f| self.rewrite_expr(f, subst))
                    .collect(),
            },
            CirExprKind::Ctor { tag } => MonoExprKind::Ctor { tag },
            CirExprKind::Field { object, index } => MonoExprKind::Field {
                object: Box::new(self.rewrite_expr(*object, subst)),
                index,
            },
            CirExprKind::Block { stmts, result } => {
                let (stmts, result) = self.rewrite_block(stmts, Some(*result), subst);
                MonoExprKind::Block {
                    stmts,
                    result: Box::new(result.unwrap_or_ice(loc, "block expression has no result")),
                }
            }
            CirExprKind::IsNil(expr) => {
                MonoExprKind::IsNil(Box::new(self.rewrite_expr(*expr, subst)))
            }
            CirExprKind::Head(expr) => {
                MonoExprKind::Head(Box::new(self.rewrite_expr(*expr, subst)))
            }
            CirExprKind::Tail(expr) => {
                MonoExprKind::Tail(Box::new(self.rewrite_expr(*expr, subst)))
            }
            CirExprKind::IsTag { expr, tag } => MonoExprKind::IsTag {
                expr: Box::new(self.rewrite_expr(*expr, subst)),
                tag,
            },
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
            CirExprKind::Cons { head, tail } => MonoExprKind::Cons {
                head: Box::new(self.rewrite_expr(*head, subst)),
                tail: Box::new(self.rewrite_expr(*tail, subst)),
            },
            CirExprKind::Print { value, newline } => MonoExprKind::Print {
                value: Box::new(self.rewrite_expr(*value, subst)),
                newline,
            },
            CirExprKind::Readln => MonoExprKind::Readln,
            CirExprKind::Readfile(path) => {
                MonoExprKind::Readfile(Box::new(self.rewrite_expr(*path, subst)))
            }
            CirExprKind::Sleep { seconds } => MonoExprKind::Sleep {
                seconds: Box::new(self.rewrite_expr(*seconds, subst)),
            },
            CirExprKind::Exit(code) => {
                MonoExprKind::Exit(Box::new(self.rewrite_expr(*code, subst)))
            }
            CirExprKind::Len(value) => {
                MonoExprKind::Len(Box::new(self.rewrite_expr(*value, subst)))
            }
            CirExprKind::Slice { value, start, end } => MonoExprKind::Slice {
                value: Box::new(self.rewrite_expr(*value, subst)),
                start: Box::new(self.rewrite_expr(*start, subst)),
                end: Box::new(self.rewrite_expr(*end, subst)),
            },
            CirExprKind::Split { value, delim } => MonoExprKind::Split {
                value: Box::new(self.rewrite_expr(*value, subst)),
                delim: Box::new(self.rewrite_expr(*delim, subst)),
            },
            CirExprKind::StrToInt(value) => {
                MonoExprKind::StrToInt(Box::new(self.rewrite_expr(*value, subst)))
            }
            CirExprKind::IntToStr(value) => {
                MonoExprKind::IntToStr(Box::new(self.rewrite_expr(*value, subst)))
            }
        };

        Located {
            node: MonoExpr {
                kind: mono_kind,
                ty: to_mono_type(&ty, subst),
            },
            loc,
        }
    }

    fn instantiate(
        &mut self,
        sym: SymbolId,
        template: &Located<Template>,
        use_type: &MonoType,
    ) -> Instance {
        let sig = &template.node.sig;
        let full = sig
            .params
            .iter()
            .rev()
            .fold(sig.ret.clone(), |acc, p| Type::Arrow {
                param: Box::new(p.clone()),
                ret: Box::new(acc),
            });
        let mut subst = HashMap::new();
        unify_one(&full, use_type, &mut subst);

        let args: Vec<_> = sig.params.iter().map(|t| to_mono_type(t, &subst)).collect();
        let ret = to_mono_type(&template.node.sig.ret, &subst);
        let instance = Instance {
            sym,
            args: args.clone(),
            ret: ret.clone(),
        };

        if self.instance_cache.insert(instance.clone()) {
            let body = self.rewrite_expr(template.node.body.clone(), &subst);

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

struct TemplateSplitter {
    templates: HashMap<SymbolId, Located<Template>>,
    concrete: HashMap<SymbolId, ConcreteSignature>,
    functions: Vec<Located<CirStmt>>,
}

impl TemplateSplitter {
    fn new() -> Self {
        Self {
            templates: HashMap::new(),
            concrete: HashMap::new(),
            functions: Vec::new(),
        }
    }

    fn run(
        mut self,
        stmts: Vec<Located<CirStmt>>,
    ) -> (
        HashMap<SymbolId, Located<Template>>,
        HashMap<SymbolId, ConcreteSignature>,
        Vec<Located<CirStmt>>,
    ) {
        let stmts = self.stmts(stmts, true);
        let mut out = mem::take(&mut self.functions);
        out.extend(stmts);
        (self.templates, self.concrete, out)
    }

    fn stmts(&mut self, stmts: Vec<Located<CirStmt>>, at_module: bool) -> Vec<Located<CirStmt>> {
        stmts
            .into_iter()
            .filter_map(|stmt| {
                let loc = stmt.loc;
                match stmt.node {
                    CirStmt::Function(CirFunction { sym, sig, body }) => {
                        let function = CirFunction {
                            sym,
                            body: self.expr(body),
                            sig,
                        };

                        if !at_module {
                            return Some(CirStmt::Function(function).at(loc));
                        }

                        if function.sig.params.iter().any(contains_var)
                            || contains_var(&function.sig.ret)
                        {
                            self.templates.insert(
                                sym,
                                Template {
                                    sig: function.sig,
                                    body: function.body,
                                }
                                .at(loc),
                            );
                        } else {
                            self.concrete.insert(
                                sym,
                                ConcreteSignature {
                                    params: function
                                        .sig
                                        .params
                                        .iter()
                                        .map(|t| to_mono_type(t, &HashMap::new()))
                                        .collect(),
                                    ret: to_mono_type(&function.sig.ret, &HashMap::new()),
                                },
                            );
                            self.functions.push(CirStmt::Function(function).at(loc));
                        }
                        None
                    }
                    CirStmt::Block(inner) => Some(CirStmt::Block(self.stmts(inner, false)).at(loc)),
                    CirStmt::Expr(expr) => {
                        Some(CirStmt::Expr(self.expr(expr.at(loc)).node).at(loc))
                    }
                }
            })
            .collect()
    }

    fn expr(&mut self, expr: Located<CirExpr>) -> Located<CirExpr> {
        let Located {
            node: CirExpr { kind, ty },
            loc,
        } = expr;

        let kind = match kind {
            CirExprKind::Block { stmts, result } => CirExprKind::Block {
                stmts: self.stmts(stmts, false),
                result: Box::new(self.expr(*result)),
            },
            CirExprKind::Unary { op, expr } => CirExprKind::Unary {
                op,
                expr: Box::new(self.expr(*expr)),
            },
            CirExprKind::Binary { left, op, right } => CirExprKind::Binary {
                left: Box::new(self.expr(*left)),
                op,
                right: Box::new(self.expr(*right)),
            },
            CirExprKind::Call { function, args } => CirExprKind::Call {
                function: Box::new(self.expr(*function)),
                args: args.into_iter().map(|a| self.expr(a)).collect(),
            },
            CirExprKind::If {
                branches,
                otherwise,
            } => CirExprKind::If {
                branches: branches
                    .into_iter()
                    .map(|(c, b)| (self.expr(c), self.expr(b)))
                    .collect(),
                otherwise: Box::new(self.expr(*otherwise)),
            },
            CirExprKind::ExhaustiveMatch { branches } => CirExprKind::ExhaustiveMatch {
                branches: branches
                    .into_iter()
                    .map(|(c, b)| (self.expr(c), self.expr(b)))
                    .collect(),
            },
            CirExprKind::Lambda { pattern, body } => CirExprKind::Lambda {
                pattern,
                body: Box::new(self.expr(*body)),
            },
            CirExprKind::List { elements } => CirExprKind::List {
                elements: elements.into_iter().map(|e| self.expr(e)).collect(),
            },
            CirExprKind::StructLit { fields } => CirExprKind::StructLit {
                fields: fields.into_iter().map(|f| self.expr(f)).collect(),
            },
            CirExprKind::Field { object, index } => CirExprKind::Field {
                object: Box::new(self.expr(*object)),
                index,
            },
            CirExprKind::LetIn {
                let_sym,
                let_value,
                in_body,
            } => CirExprKind::LetIn {
                let_sym,
                let_value: Box::new(self.expr(*let_value)),
                in_body: Box::new(self.expr(*in_body)),
            },
            CirExprKind::IsNil(expr) => CirExprKind::IsNil(Box::new(self.expr(*expr))),
            CirExprKind::Head(expr) => CirExprKind::Head(Box::new(self.expr(*expr))),
            CirExprKind::Tail(expr) => CirExprKind::Tail(Box::new(self.expr(*expr))),
            CirExprKind::IsTag { expr, tag } => CirExprKind::IsTag {
                expr: Box::new(self.expr(*expr)),
                tag,
            },
            CirExprKind::Cons { head, tail } => CirExprKind::Cons {
                head: Box::new(self.expr(*head)),
                tail: Box::new(self.expr(*tail)),
            },
            CirExprKind::Print { value, newline } => CirExprKind::Print {
                value: Box::new(self.expr(*value)),
                newline,
            },
            CirExprKind::Sleep { seconds } => CirExprKind::Sleep {
                seconds: Box::new(self.expr(*seconds)),
            },
            CirExprKind::Exit(code) => CirExprKind::Exit(Box::new(self.expr(*code))),
            CirExprKind::Len(value) => CirExprKind::Len(Box::new(self.expr(*value))),
            CirExprKind::Slice { value, start, end } => CirExprKind::Slice {
                value: Box::new(self.expr(*value)),
                start: Box::new(self.expr(*start)),
                end: Box::new(self.expr(*end)),
            },
            CirExprKind::Readfile(path) => CirExprKind::Readfile(Box::new(self.expr(*path))),
            CirExprKind::Split { value, delim } => CirExprKind::Split {
                value: Box::new(self.expr(*value)),
                delim: Box::new(self.expr(*delim)),
            },
            CirExprKind::StrToInt(value) => CirExprKind::StrToInt(Box::new(self.expr(*value))),
            CirExprKind::IntToStr(value) => CirExprKind::IntToStr(Box::new(self.expr(*value))),
            kind @ (CirExprKind::Lit(_)
            | CirExprKind::Ident(_)
            | CirExprKind::Param(_)
            | CirExprKind::Ctor { .. }
            | CirExprKind::Readln) => kind,
        };

        CirExpr { kind, ty }.at(loc)
    }
}

fn split_templates(
    stmts: Vec<Located<CirStmt>>,
) -> (
    HashMap<SymbolId, Located<Template>>,
    HashMap<SymbolId, ConcreteSignature>,
    Vec<Located<CirStmt>>,
) {
    TemplateSplitter::new().run(stmts)
}

fn to_mono_type(ty: &Type, subst: &HashMap<TypeVar, MonoType>) -> MonoType {
    match ty.chase() {
        Type::Var(n) => subst
            .get(&n)
            .cloned()
            .unwrap_or_else(|| unimplemented!("unconstrained type variable")),
        Type::Bool => MonoType::Bool,
        Type::Int => MonoType::Int,
        Type::Float => MonoType::Float,
        Type::Str => MonoType::Str,
        Type::Unit => MonoType::Unit,
        Type::Arrow { param, ret } => MonoType::Arrow {
            param: Box::new(to_mono_type(&param, subst)),
            ret: Box::new(to_mono_type(&ret, subst)),
        },
        Type::Action { .. } => unreachable!("actions must be erased before monomorphization"),
        Type::List { elements } => MonoType::List {
            elements: Box::new(to_mono_type(&elements, subst)),
        },
        Type::Named(sym, args) => MonoType::Named(
            sym,
            args.iter().map(|arg| to_mono_type(arg, subst)).collect(),
        ),
    }
}

fn contains_var(ty: &Type) -> bool {
    match ty {
        Type::Var(_) => true,
        Type::Arrow { param, ret } => contains_var(param) || contains_var(ret),
        Type::Action { ret } => contains_var(ret),
        Type::List { elements } => contains_var(elements),
        Type::Named(_, args) => args.iter().any(contains_var),
        Type::Bool | Type::Float | Type::Int | Type::Str | Type::Unit => false,
    }
}

fn unify_one(generic: &Type, concrete: &MonoType, subst: &mut HashMap<TypeVar, MonoType>) {
    match (generic.chase(), concrete) {
        (Type::Var(n), c) => match subst.get(&n) {
            Some(prev) => assert_eq!(prev, c, "conflicting bindings for {n:?}"),
            None => {
                subst.insert(n, c.clone());
            }
        },
        (Type::Arrow { param: gp, ret: gr }, MonoType::Arrow { param: cp, ret: cr }) => {
            unify_one(&gp, cp, subst);
            unify_one(&gr, cr, subst);
        }
        (Type::List { elements: g }, MonoType::List { elements: c }) => unify_one(&g, c, subst),
        (Type::Named(g, gargs), MonoType::Named(c, cargs)) => {
            assert_eq!(g, *c, "conflicting named types");
            assert_eq!(gargs.len(), cargs.len(), "conflicting type argument counts");
            for (generic, concrete) in gargs.iter().zip(cargs) {
                unify_one(generic, concrete, subst);
            }
        }
        (Type::Bool, MonoType::Bool)
        | (Type::Int, MonoType::Int)
        | (Type::Float, MonoType::Float)
        | (Type::Str, MonoType::Str)
        | (Type::Unit, MonoType::Unit) => {}
        (g, c) => unreachable!("mono mismatch: {g:?} vs {c:?}"),
    }
}
