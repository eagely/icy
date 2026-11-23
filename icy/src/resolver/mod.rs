mod ids;
mod print;
mod resolved_clause;
mod resolved_expr;
mod resolved_stmt;
mod scope;
mod signature;
mod symbol;

pub use ids::SymbolId;
pub use print::Pretty;
pub use resolved_clause::ResolvedClause;
pub use resolved_expr::ResolvedExpr;
pub use resolved_stmt::{ResolvedFunction, ResolvedStmt};
pub use signature::Signature;
pub use symbol::Symbol;

use crate::{
    diagnostics::{ErrorKind, Result, UnwrapOrIce},
    err,
    intrinsics::Intrinsic,
    model::{Loc, Located, LocatedExt as _, Pat},
    parser::{Clause, UnresolvedExpr, UnresolvedPat, UnresolvedStmt},
    resolver::{
        ids::ScopeId,
        scope::{Scope, ScopeKind},
    },
};
use oxc_index::IndexVec;
use std::collections::{HashMap, HashSet};

#[derive(Debug)]
pub struct Resolved {
    pub private_symbols: HashSet<String>,
    pub ast: Vec<Located<ResolvedStmt>>,
    pub builtins: HashMap<&'static str, SymbolId>,
}

impl Resolved {
    pub fn intrinsics(&self) -> HashMap<Intrinsic, SymbolId> {
        Intrinsic::ALL
            .iter()
            .filter_map(|&intrinsic| {
                self.builtins
                    .get(intrinsic.name())
                    .map(|&sym| (intrinsic, sym))
            })
            .collect()
    }
}

pub fn resolve(
    stmts: Vec<Located<UnresolvedStmt>>,
    names: &mut IndexVec<SymbolId, Located<String>>,
) -> Result<Resolved> {
    let mut scopes: IndexVec<ScopeId, Scope> = IndexVec::new();
    let root = scopes.push(Scope::new(ScopeKind::Module, None));
    let mut resolver = Resolver {
        names,
        info: HashMap::new(),
        scopes,
        current: root,
    };
    let builtins = Intrinsic::ALL
        .iter()
        .map(|intrinsic| {
            let name = intrinsic.name();
            let sym = resolver.insert(name.to_string(), Symbol::Function, Loc::zero(), true);
            (name, sym)
        })
        .collect();
    let ast = resolver.resolve_stmts(stmts)?;

    let private = resolver.scopes[root]
        .names
        .values()
        .filter(|&id| !resolver.info[id].public)
        .map(|id| resolver.names[*id].node.clone())
        .collect();

    Ok(Resolved {
        private_symbols: private,
        ast,
        builtins,
    })
}

struct SymbolInfo {
    kind: Symbol,
    public: bool,
}

struct Resolver<'n> {
    names: &'n mut IndexVec<SymbolId, Located<String>>,
    info: HashMap<SymbolId, SymbolInfo>,
    scopes: IndexVec<ScopeId, Scope>,
    current: ScopeId,
}

impl Resolver<'_> {
    fn resolve_stmts(
        &mut self,
        stmts: Vec<Located<UnresolvedStmt>>,
    ) -> Result<Vec<Located<ResolvedStmt>>> {
        let mut declared = self.hoist(&stmts)?;
        Ok(stmts
            .into_iter()
            .map(|s| self.resolve_stmt(s, &mut declared))
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .flatten()
            .collect())
    }

    fn resolve_stmt(
        &mut self,
        stmt: Located<UnresolvedStmt>,
        declared: &mut HashMap<String, Located<Signature>>,
    ) -> Result<Option<Located<ResolvedStmt>>> {
        let loc = stmt.loc;
        let lowered = match stmt.node {
            UnresolvedStmt::Use { .. } | UnresolvedStmt::FunctionDeclaration { .. } => {
                return Ok(None);
            }

            UnresolvedStmt::FunctionDefinition { name, clauses } => {
                let sym = self.scopes[self.current]
                    .get(&name.node)
                    .unwrap_or_ice(name.loc, "function was not hoisted correctly");
                let declared = declared.remove(&name.node);
                let clauses = clauses
                    .into_iter()
                    .map(|c| self.resolve_clause(c))
                    .collect::<Result<Vec<_>>>()?;

                ResolvedStmt::Function(ResolvedFunction {
                    sym,
                    declared,
                    clauses,
                })
            }

            UnresolvedStmt::Expr(expr) => ResolvedStmt::Expr(self.resolve_expr(expr.at(loc))?.node),

            UnresolvedStmt::Impure(inner) => {
                let lowered = self.with_scope(ScopeKind::Block, |r| r.resolve_stmts(inner))?;
                ResolvedStmt::Impure(lowered)
            }
        }
        .at(loc);

        Ok(Some(lowered))
    }

    fn resolve_expr(&mut self, expr: Located<UnresolvedExpr>) -> Result<Located<ResolvedExpr>> {
        let loc = expr.loc;
        Ok(match expr.node {
            UnresolvedExpr::Lit(value) => ResolvedExpr::Lit(value),
            UnresolvedExpr::Ident(name) => {
                let sym = self.lookup(&name.at(loc))?;
                ResolvedExpr::Ident(sym)
            }
            UnresolvedExpr::Unary { op, expr } => ResolvedExpr::Unary {
                op,
                expr: Box::new(self.resolve_expr(*expr)?),
            },
            UnresolvedExpr::Binary { left, op, right } => ResolvedExpr::Binary {
                left: Box::new(self.resolve_expr(*left)?),
                op,
                right: Box::new(self.resolve_expr(*right)?),
            },
            UnresolvedExpr::Call { function, arg } => ResolvedExpr::Call {
                function: Box::new(self.resolve_expr(*function)?),
                arg: Box::new(self.resolve_expr(*arg)?),
            },
            UnresolvedExpr::If {
                branches,
                otherwise,
            } => ResolvedExpr::If {
                branches: branches
                    .into_iter()
                    .map(|(c, b)| Ok((self.resolve_expr(c)?, self.resolve_expr(b)?)))
                    .collect::<Result<Vec<_>>>()?,
                otherwise: Box::new(self.resolve_expr(*otherwise)?),
            },
            UnresolvedExpr::Lambda { pattern, body } => {
                self.with_scope(ScopeKind::Lambda, |r| {
                    let pattern = r.resolve_pattern(pattern)?;
                    let body = Box::new(r.resolve_expr(*body)?);

                    Ok(ResolvedExpr::Lambda { pattern, body })
                })?
            }
            UnresolvedExpr::List { elements } => ResolvedExpr::List {
                elements: elements
                    .into_iter()
                    .map(|e| self.resolve_expr(e))
                    .collect::<Result<Vec<_>>>()?,
            },
            UnresolvedExpr::Block { stmts, result } => self.with_scope(ScopeKind::Block, |r| {
                let stmts = r.resolve_stmts(stmts)?;
                let result = Box::new(r.resolve_expr(*result)?);
                Ok(ResolvedExpr::Block { stmts, result })
            })?,
            UnresolvedExpr::Path { segments, item } => self.resolve_path(&segments, item, loc)?,
        }
        .at(loc))
    }

    fn hoist(
        &mut self,
        stmts: &[Located<UnresolvedStmt>],
    ) -> Result<HashMap<String, Located<Signature>>> {
        let at_root = self.scopes[self.current].kind == ScopeKind::Module;
        let mut declared: HashMap<String, Located<Signature>> = HashMap::new();

        for stmt in stmts {
            match &stmt.node {
                UnresolvedStmt::Use { path, name, public } => {
                    if *public && !at_root {
                        return err!(
                            ErrorKind::StrayVisibilityModifier,
                            stmt.loc,
                            "`pub use` is only allowed at module level"
                        );
                    }
                    self.define(
                        name,
                        Symbol::Module {
                            path: path.node.clone(),
                        },
                        *public,
                    )?;
                }
                UnresolvedStmt::FunctionDefinition { name, clauses } => {
                    let arity = clauses.first().map_or(0, |c| c.patterns.len());
                    if clauses.iter().any(|c| c.patterns.len() != arity) {
                        return err!(
                            ErrorKind::ArityMismatch,
                            name.loc,
                            format!("The function `{}` has mismatched clause arities", name.node)
                        );
                    }
                    self.define(name, Symbol::Function, at_root)?;
                }
                UnresolvedStmt::FunctionDeclaration { name, signature } => {
                    if declared.contains_key(&name.node) {
                        return err!(
                            ErrorKind::DuplicateName,
                            name.loc,
                            format!("`{}` is already declared", name.node)
                        );
                    }
                    declared.insert(name.node.clone(), signature.clone().at(name.loc));
                }
                UnresolvedStmt::Expr(_) | UnresolvedStmt::Impure(_) => {}
            }
        }

        for (name, decl) in &declared {
            match self.scopes[self.current].get(name) {
                Some(id) if matches!(self.info[&id].kind, Symbol::Function) => {}
                Some(id) => {
                    return err!(
                        ErrorKind::DuplicateName,
                        decl.loc,
                        format!(
                            "`{}` is declared as a function but defined as a {}",
                            name,
                            self.info[&id].kind.describe()
                        )
                    );
                }
                None => {
                    return err!(
                        ErrorKind::InvalidIdentifier,
                        decl.loc,
                        format!("`{}` is declared but never defined in this scope", name)
                    );
                }
            }
        }

        Ok(declared)
    }

    fn resolve_path(
        &self,
        segments: &[Located<String>],
        item: Located<String>,
        loc: Loc,
    ) -> Result<ResolvedExpr> {
        let (head, rest) = segments
            .split_first()
            .unwrap_or_ice(loc, "Module path has no segments before item");

        let sym = self.lookup(head)?;
        let module = match &self.info[&sym].kind {
            Symbol::Module { path } => path.clone(),
            other => {
                return err!(
                    ErrorKind::UnsupportedExpr,
                    head.loc,
                    format!(
                        "Expected `{}` to be a module, found {}",
                        head.node,
                        other.describe()
                    )
                );
            }
        };

        if !rest.is_empty() {
            unimplemented!("Nested module paths are unsupported");
        }

        Ok(ResolvedExpr::Path { module, item })
    }

    fn resolve_clause(&mut self, clause: Clause) -> Result<ResolvedClause> {
        self.with_scope(ScopeKind::Clause, |r| {
            let patterns = r.resolve_patterns(clause.patterns)?;
            let body = r.resolve_expr(clause.body)?;
            Ok(ResolvedClause { patterns, body })
        })
    }

    fn resolve_pattern(&mut self, pat: Located<UnresolvedPat>) -> Result<Located<Pat>> {
        let names = collect_binders(&pat)?;
        let ids = self.bind_names(names);
        apply_ids(pat, &ids)
    }

    fn resolve_patterns(&mut self, pats: Vec<Located<UnresolvedPat>>) -> Result<Vec<Located<Pat>>> {
        let mut names = Vec::new();
        for pat in &pats {
            names = merge_unique(names, collect_binders(pat)?)?;
        }
        let ids = self.bind_names(names);
        pats.into_iter().map(|p| apply_ids(p, &ids)).collect()
    }

    fn bind_names(&mut self, names: Vec<Located<String>>) -> HashMap<String, SymbolId> {
        let mut ids = HashMap::with_capacity(names.len());
        for name in names {
            let id = self.insert(name.node.clone(), Symbol::Param, name.loc, false);
            ids.insert(name.node, id);
        }
        ids
    }

    fn with_scope<T>(
        &mut self,
        kind: ScopeKind,
        f: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let parent = self.current;
        self.current = self.scopes.push(Scope::new(kind, Some(parent)));
        let out = f(self);
        self.current = parent;
        out
    }

    fn insert(&mut self, name: String, kind: Symbol, loc: Loc, public: bool) -> SymbolId {
        let scope = self.current;
        let id = self.names.push(name.clone().at(loc));
        self.info.insert(id, SymbolInfo { kind, public });
        self.scopes[scope].names.insert(name, id);
        id
    }

    fn define(&mut self, name: &Located<String>, kind: Symbol, public: bool) -> Result<()> {
        if let Some(existing) = self.scopes[self.current].get(&name.node) {
            let hint = match (&self.info[&existing].kind, &kind) {
                (Symbol::Function, Symbol::Function) => " (clauses of a function must be adjacent)",
                _ => "",
            };
            return err!(
                ErrorKind::DuplicateName,
                name.loc,
                format!("`{}` is already defined in this scope{hint}", name.node)
            );
        }
        self.insert(name.node.clone(), kind, name.loc, public);
        Ok(())
    }

    fn lookup(&self, name: &Located<String>) -> Result<SymbolId> {
        let mut scope = Some(self.current);
        while let Some(id) = scope {
            let s = &self.scopes[id];
            if let Some(found) = s.get(&name.node) {
                return Ok(found);
            }
            scope = s.parent;
        }
        err!(
            ErrorKind::InvalidIdentifier,
            name.loc,
            format!("Unknown identifier `{}`", name.node)
        )
    }
}

fn apply_ids(pat: Located<UnresolvedPat>, ids: &HashMap<String, SymbolId>) -> Result<Located<Pat>> {
    let loc = pat.loc;
    let node = match pat.node {
        UnresolvedPat::Any => Pat::Any,
        UnresolvedPat::EmptyList => Pat::EmptyList,
        UnresolvedPat::Lit(value) => Pat::Lit(value),
        UnresolvedPat::Param(name) => Pat::Param(ids[&name]),
        UnresolvedPat::Cons { x, xs } => Pat::Cons {
            x: Box::new(apply_ids(*x, ids)?),
            xs: Box::new(apply_ids(*xs, ids)?),
        },
        UnresolvedPat::Group { patterns } => Pat::Group {
            patterns: patterns
                .into_iter()
                .map(|p| apply_ids(p, ids))
                .collect::<Result<Vec<_>>>()?,
        },
    };
    Ok(node.at(loc))
}

fn collect_binders(pat: &Located<UnresolvedPat>) -> Result<Vec<Located<String>>> {
    match &pat.node {
        UnresolvedPat::Any | UnresolvedPat::Lit(_) | UnresolvedPat::EmptyList => Ok(Vec::new()),
        UnresolvedPat::Param(name) => Ok(vec![name.clone().at(pat.loc)]),
        UnresolvedPat::Cons { x, xs } => {
            Ok(merge_unique(collect_binders(x)?, collect_binders(xs)?)?)
        }
        UnresolvedPat::Group { patterns } => {
            let mut alts = patterns.iter();
            let Some(first) = alts.next() else {
                return Ok(Vec::new());
            };
            let expected = collect_binders(first)?;
            let expected_names: HashSet<&String> = expected.iter().map(|n| &n.node).collect();

            for alt in alts {
                let bound = collect_binders(alt)?;
                let names: HashSet<&String> = bound.iter().map(|n| &n.node).collect();
                if names != expected_names {
                    return err!(
                        ErrorKind::InconsistentBindings,
                        pat.loc,
                        "All alternatives in an `|` pattern must bind the same variables"
                    );
                }
            }
            Ok(expected)
        }
    }
}

fn merge_unique(
    mut into: Vec<Located<String>>,
    more: Vec<Located<String>>,
) -> Result<Vec<Located<String>>> {
    for name in more {
        if into.iter().any(|existing| existing.node == name.node) {
            return err!(
                ErrorKind::DuplicateBinding,
                name.loc,
                format!("`{name}` is bound more than once here")
            );
        }
        into.push(name);
    }
    Ok(into)
}
