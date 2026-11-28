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
pub use symbol::{BuiltinType, Symbol};

use crate::{
    diagnostics::{ErrorKind, Result, UnwrapOrIce},
    err,
    intrinsics::Intrinsic,
    model::{Loc, Located, LocatedExt as _, Pat, Type, TypeVar},
    parser::{Clause, SourceExpr, SourcePat, SourceSignature, SourceStmt, SourceType},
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

pub type Symbols = IndexVec<SymbolId, Located<String>>;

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
    stmts: Vec<Located<SourceStmt>>,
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
    for builtin in BuiltinType::ALL {
        resolver.insert(
            builtin.name().to_string(),
            Symbol::BuiltinType(builtin),
            Loc::zero(),
            true,
        );
    }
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
    members: HashMap<String, SymbolId>,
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
        stmts: Vec<Located<SourceStmt>>,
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
        stmt: Located<SourceStmt>,
        declared: &mut HashMap<String, Located<SourceSignature>>,
    ) -> Result<Option<Located<ResolvedStmt>>> {
        let loc = stmt.loc;
        let lowered = match stmt.node {
            SourceStmt::Use { .. } | SourceStmt::FunctionDeclaration { .. } => {
                return Ok(None);
            }
            SourceStmt::FunctionDefinition { name, clauses } => {
                let sym = self.scopes[self.current]
                    .get(&name.node)
                    .unwrap_or_ice(name.loc, "function was not hoisted correctly");
                let declared = declared.remove(&name.node);
                let declared = declared
                    .map(|sig| self.resolve_signature(sig))
                    .transpose()?;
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
            SourceStmt::Expr(expr) => ResolvedStmt::Expr(self.resolve_expr(expr.at(loc))?.node),
            SourceStmt::Impure(inner) => {
                ResolvedStmt::Impure(self.with_scope(ScopeKind::Block, |r| r.resolve_stmts(inner))?)
            }
            SourceStmt::Enum {
                name,
                variants: items,
            } => {
                let sym = self.scopes[self.current]
                    .get(&name.node)
                    .unwrap_or_ice(name.loc, "enum was not hoisted correctly");
                let items = items
                    .into_iter()
                    .map(|item| self.lookup_member(sym, &item))
                    .collect::<Result<Vec<_>>>()?;

                ResolvedStmt::Enum { name: sym, items }
            }
            SourceStmt::Struct { name, fields } => {
                let sym = self.scopes[self.current]
                    .get(&name.node)
                    .unwrap_or_ice(name.loc, "struct was not hoisted correctly");
                let mut vars = HashMap::new();
                let mut resolved_fields = Vec::with_capacity(fields.len());
                for (field, ty) in fields {
                    if ty.node.contains_var() {
                        return err!(
                            ErrorKind::UnsupportedExpr,
                            ty.loc,
                            format!(
                                "Generic struct fields are not supported yet (`{}` is a type variable)",
                                field.node
                            )
                        );
                    }
                    let field = self.lookup_member(sym, &field)?;
                    let type_loc = ty.loc;
                    let ty = self.resolve_type(ty, &mut vars)?.at(type_loc);
                    resolved_fields.push((field, ty));
                }

                ResolvedStmt::Struct {
                    name: sym,
                    fields: resolved_fields,
                }
            }
        }
        .at(loc);

        Ok(Some(lowered))
    }

    fn resolve_expr(&mut self, expr: Located<SourceExpr>) -> Result<Located<ResolvedExpr>> {
        let loc = expr.loc;
        Ok(match expr.node {
            SourceExpr::Lit(value) => ResolvedExpr::Lit(value),
            SourceExpr::Ident(name) => {
                let name = name.at(loc);
                let sym = self.lookup(&name)?;
                match self.info[&sym].kind {
                    Symbol::Function | Symbol::Param => ResolvedExpr::Ident(sym),
                    ref other => {
                        return err!(
                            ErrorKind::UnsupportedExpr,
                            loc,
                            format!(
                                "Expected `{}` to be a value, found {}",
                                name.node,
                                other.describe()
                            )
                        );
                    }
                }
            }
            SourceExpr::Unary { op, expr } => ResolvedExpr::Unary {
                op,
                expr: Box::new(self.resolve_expr(*expr)?),
            },
            SourceExpr::Binary { left, op, right } => ResolvedExpr::Binary {
                left: Box::new(self.resolve_expr(*left)?),
                op,
                right: Box::new(self.resolve_expr(*right)?),
            },
            SourceExpr::Call { function, arg } => ResolvedExpr::Call {
                function: Box::new(self.resolve_expr(*function)?),
                arg: Box::new(self.resolve_expr(*arg)?),
            },
            SourceExpr::If {
                branches,
                otherwise,
            } => ResolvedExpr::If {
                branches: branches
                    .into_iter()
                    .map(|(c, b)| Ok((self.resolve_expr(c)?, self.resolve_expr(b)?)))
                    .collect::<Result<Vec<_>>>()?,
                otherwise: Box::new(self.resolve_expr(*otherwise)?),
            },
            SourceExpr::Lambda { pattern, body } => self.with_scope(ScopeKind::Lambda, |r| {
                let pattern = r.resolve_pattern(pattern)?;
                let body = Box::new(r.resolve_expr(*body)?);

                Ok(ResolvedExpr::Lambda { pattern, body })
            })?,
            SourceExpr::List { elements } => ResolvedExpr::List {
                elements: elements
                    .into_iter()
                    .map(|e| self.resolve_expr(e))
                    .collect::<Result<Vec<_>>>()?,
            },
            SourceExpr::StructLit { name, fields } => {
                let owner = self.lookup(&name)?;
                if !matches!(self.info[&owner].kind, Symbol::Struct) {
                    return err!(
                        ErrorKind::UnsupportedExpr,
                        name.loc,
                        format!(
                            "Expected `{}` to be a struct, found {}",
                            name.node,
                            self.info[&owner].kind.describe()
                        )
                    );
                }
                let fields = fields
                    .into_iter()
                    .map(|(field, value)| Ok((field, self.resolve_expr(value)?)))
                    .collect::<Result<Vec<_>>>()?;
                ResolvedExpr::StructLit { owner, fields }
            }
            SourceExpr::Block { stmts, result } => self.with_scope(ScopeKind::Block, |r| {
                let stmts = r.resolve_stmts(stmts)?;
                let result = Box::new(r.resolve_expr(*result)?);
                Ok(ResolvedExpr::Block { stmts, result })
            })?,
            SourceExpr::Path { segments, item } => self.resolve_path(&segments, item, loc)?,
        }
        .at(loc))
    }

    fn hoist(
        &mut self,
        stmts: &[Located<SourceStmt>],
    ) -> Result<HashMap<String, Located<SourceSignature>>> {
        let at_root = self.scopes[self.current].kind == ScopeKind::Module;
        let mut declared: HashMap<String, Located<SourceSignature>> = HashMap::new();

        for stmt in stmts {
            match &stmt.node {
                SourceStmt::Use { path, name, public } => {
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
                SourceStmt::FunctionDefinition { name, clauses } => {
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
                SourceStmt::FunctionDeclaration { name, signature } => {
                    if declared.contains_key(&name.node) {
                        return err!(
                            ErrorKind::DuplicateName,
                            name.loc,
                            format!("`{}` is already declared", name.node)
                        );
                    }
                    declared.insert(name.node.clone(), signature.clone().at(name.loc));
                }
                SourceStmt::Enum { name, variants } => {
                    let owner = self.define(name, Symbol::Enum, at_root)?;
                    for (tag, variant) in variants.iter().enumerate() {
                        let tag = u32::try_from(tag)
                            .unwrap_or_ice(name.loc, "enum has more variants than fit in u32");
                        self.define_member(owner, variant, Symbol::Variant { tag })?;
                    }
                }
                SourceStmt::Struct { name, fields } => {
                    let owner = self.define(name, Symbol::Struct, at_root)?;
                    for (field, _) in fields {
                        self.define_member(owner, field, Symbol::Field)?;
                    }
                }
                SourceStmt::Expr(_) | SourceStmt::Impure(_) => {}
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
            .unwrap_or_ice(loc, "Path has no segments before item");

        let sym = self.lookup(head)?;
        match &self.info[&sym].kind {
            Symbol::Module { path } => {
                if !rest.is_empty() {
                    unimplemented!("Nested module paths are unsupported");
                }
                Ok(ResolvedExpr::Path {
                    module: path.clone(),
                    item,
                })
            }
            Symbol::Enum => {
                if !rest.is_empty() {
                    return err!(
                        ErrorKind::UnsupportedExpr,
                        rest[0].loc,
                        "Nested enum paths are not supported"
                    );
                }
                let variant = self.lookup_member(sym, &item)?;
                Ok(ResolvedExpr::Ctor {
                    owner: sym,
                    variant,
                    tag: self.variant_tag(variant),
                })
            }
            Symbol::Param | Symbol::Function => {
                let mut object = ResolvedExpr::Ident(sym).at(head.loc);
                for field in rest {
                    let field_loc = field.loc;
                    object = ResolvedExpr::Field {
                        object: Box::new(object),
                        field: field.clone(),
                    }
                    .at(head.loc.merge(field_loc));
                }
                Ok(ResolvedExpr::Field {
                    object: Box::new(object),
                    field: item,
                })
            }
            other => err!(
                ErrorKind::UnsupportedExpr,
                head.loc,
                format!(
                    "Expected `{}` to be a value, module, or enum, found {}",
                    head.node,
                    other.describe()
                )
            ),
        }
    }

    fn variant_tag(&self, variant: SymbolId) -> u32 {
        match &self.info[&variant].kind {
            Symbol::Variant { tag } => *tag,
            _ => unreachable!("enum members are variants"),
        }
    }

    fn apply_ids(
        &self,
        pat: Located<SourcePat>,
        ids: &HashMap<String, SymbolId>,
    ) -> Result<Located<Pat>> {
        let loc = pat.loc;
        let node = match pat.node {
            SourcePat::Any => Pat::Any,
            SourcePat::EmptyList => Pat::EmptyList,
            SourcePat::Lit(value) => Pat::Lit(value),
            SourcePat::Param(name) => Pat::Param(ids[&name]),
            SourcePat::Ctor { segments, item } => {
                self.resolve_ctor_pattern(&segments, &item, loc)?
            }
            SourcePat::Cons { x, xs } => Pat::Cons {
                x: Box::new(self.apply_ids(*x, ids)?),
                xs: Box::new(self.apply_ids(*xs, ids)?),
            },
            SourcePat::Group { patterns } => Pat::Group {
                patterns: patterns
                    .into_iter()
                    .map(|p| self.apply_ids(p, ids))
                    .collect::<Result<Vec<_>>>()?,
            },
        };
        Ok(node.at(loc))
    }

    fn resolve_ctor_pattern(
        &self,
        segments: &[Located<String>],
        item: &Located<String>,
        loc: Loc,
    ) -> Result<Pat> {
        let Some((head, rest)) = segments.split_first() else {
            return err!(
                ErrorKind::UnsupportedExpr,
                loc,
                format!(
                    "Constructor pattern `{}` must be qualified with its enum, e.g. `Color.{}`",
                    item.node, item.node
                )
            );
        };

        let owner = self.lookup(head)?;
        if !matches!(self.info[&owner].kind, Symbol::Enum) {
            return err!(
                ErrorKind::UnsupportedExpr,
                head.loc,
                format!(
                    "Expected `{}` to be an enum, found {}",
                    head.node,
                    self.info[&owner].kind.describe()
                )
            );
        }
        if !rest.is_empty() {
            return err!(
                ErrorKind::UnsupportedExpr,
                rest[0].loc,
                "Nested enum paths are not supported"
            );
        }

        let variant = self.lookup_member(owner, item)?;
        Ok(Pat::Ctor {
            owner,
            variant,
            tag: self.variant_tag(variant),
        })
    }

    fn resolve_clause(&mut self, clause: Clause) -> Result<ResolvedClause> {
        self.with_scope(ScopeKind::Clause, |r| {
            let patterns = r.resolve_patterns(clause.patterns)?;
            let body = r.resolve_expr(clause.body)?;
            Ok(ResolvedClause { patterns, body })
        })
    }

    fn resolve_pattern(&mut self, pat: Located<SourcePat>) -> Result<Located<Pat>> {
        let names = collect_binders(&pat)?;
        let ids = self.bind_names(names);
        self.apply_ids(pat, &ids)
    }

    fn resolve_patterns(&mut self, pats: Vec<Located<SourcePat>>) -> Result<Vec<Located<Pat>>> {
        let mut names = Vec::new();
        for pat in &pats {
            names = merge_unique(names, collect_binders(pat)?)?;
        }
        let ids = self.bind_names(names);
        pats.into_iter().map(|p| self.apply_ids(p, &ids)).collect()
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
        self.info.insert(
            id,
            SymbolInfo {
                kind,
                public,
                members: HashMap::new(),
            },
        );
        self.scopes[scope].names.insert(name, id);
        id
    }

    fn define_member(
        &mut self,
        owner: SymbolId,
        name: &Located<String>,
        kind: Symbol,
    ) -> Result<SymbolId> {
        if self.info[&owner].members.contains_key(&name.node) {
            return err!(
                ErrorKind::DuplicateName,
                name.loc,
                format!(
                    "`{}` is already defined in `{}`",
                    name.node, self.names[owner].node
                )
            );
        }
        let public = self.info[&owner].public;
        let id = self.names.push(name.node.clone().at(name.loc));
        self.info.insert(
            id,
            SymbolInfo {
                kind,
                public,
                members: HashMap::new(),
            },
        );
        self.info
            .get_mut(&owner)
            .unwrap_or_ice(name.loc, "member owner was not hoisted correctly")
            .members
            .insert(name.node.clone(), id);
        Ok(id)
    }

    fn lookup_member(&self, owner: SymbolId, name: &Located<String>) -> Result<SymbolId> {
        match self.info[&owner].members.get(&name.node).copied() {
            Some(member) => Ok(member),
            None => err!(
                ErrorKind::InvalidIdentifier,
                name.loc,
                format!("`{}` has no member `{}`", self.names[owner].node, name.node)
            ),
        }
    }

    fn define(&mut self, name: &Located<String>, kind: Symbol, public: bool) -> Result<SymbolId> {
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
        Ok(self.insert(name.node.clone(), kind, name.loc, public))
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

    fn resolve_type(
        &self,
        ty: Located<SourceType>,
        vars: &mut HashMap<String, TypeVar>,
    ) -> Result<Type> {
        let loc = ty.loc;
        match ty.node {
            SourceType::Named(name) => {
                let sym = self.lookup(&name)?;
                match &self.info[&sym].kind {
                    Symbol::BuiltinType(builtin) => Ok(builtin.to_type()),
                    Symbol::Enum | Symbol::Struct => Ok(Type::Named(sym)),
                    other => err!(
                        ErrorKind::InvalidIdentifier,
                        loc,
                        format!(
                            "Expected a type, found {} `{}`",
                            other.describe(),
                            name.node
                        )
                    ),
                }
            }
            SourceType::Unit => Ok(Type::Unit),
            SourceType::Var(name) => {
                let var = vars.entry(name.node).or_insert_with(TypeVar::fresh);
                Ok(Type::Var(var.clone()))
            }
            SourceType::List(elements) => Ok(Type::List {
                elements: Box::new(self.resolve_type(*elements, vars)?),
            }),
            SourceType::Arrow { param, ret } => Ok(Type::Arrow {
                param: Box::new(self.resolve_type(*param, vars)?),
                ret: Box::new(self.resolve_type(*ret, vars)?),
            }),
        }
    }

    fn resolve_signature(&self, sig: Located<SourceSignature>) -> Result<Located<Signature>> {
        let loc = sig.loc;
        let mut vars = HashMap::new();
        let params = sig
            .node
            .params
            .into_iter()
            .map(|param| {
                let loc = param.loc;
                self.resolve_type(param, &mut vars).map(|ty| ty.at(loc))
            })
            .collect::<Result<Vec<_>>>()?;
        let ret_loc = sig.node.ret.loc;
        let ret = self.resolve_type(sig.node.ret, &mut vars)?.at(ret_loc);
        Ok(Signature { params, ret }.at(loc))
    }
}

fn collect_binders(pat: &Located<SourcePat>) -> Result<Vec<Located<String>>> {
    match &pat.node {
        SourcePat::Any | SourcePat::Lit(_) | SourcePat::EmptyList | SourcePat::Ctor { .. } => {
            Ok(Vec::new())
        }
        SourcePat::Param(name) => Ok(vec![name.clone().at(pat.loc)]),
        SourcePat::Cons { x, xs } => Ok(merge_unique(collect_binders(x)?, collect_binders(xs)?)?),
        SourcePat::Group { patterns } => {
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
