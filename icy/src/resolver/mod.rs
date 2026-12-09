mod ids;
mod interface;
mod print;
mod resolved_clause;
mod resolved_expr;
mod resolved_stmt;
mod scope;
mod signature;
mod symbol;

pub use ids::SymbolId;
pub use interface::ModuleInterface;
pub use print::Pretty;
pub use resolved_clause::ResolvedClause;
pub use resolved_expr::ResolvedExpr;
pub use resolved_stmt::{ResolvedFunction, ResolvedStmt};
pub use signature::Signature;
pub use symbol::{Symbol, SymbolTable, Symbols};

use crate::{
    diagnostics::{ErrorKind, Result, UnwrapOrIce},
    err,
    intrinsics::Intrinsic,
    model::{Lit, Loc, Located, LocatedExt as _, Pat, Type, TypeVar},
    parser::{Clause, SourceExpr, SourcePat, SourceSignature, SourceStmt, SourceType},
    resolver::{
        ids::ScopeId,
        scope::{Scope, ScopeKind},
    },
};
use oxc_index::IndexVec;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
};

#[derive(Debug)]
pub struct Resolved {
    pub ast: Vec<Located<ResolvedStmt>>,
    pub interface: ModuleInterface,
}

pub fn resolve(
    stmts: Vec<Located<SourceStmt>>,
    table: &mut SymbolTable,
    imports: &HashMap<PathBuf, Rc<ModuleInterface>>,
) -> Result<Resolved> {
    let mut scopes: IndexVec<ScopeId, Scope> = IndexVec::new();
    let root = scopes.push(Scope::new(ScopeKind::Module, None));
    let mut resolver = Resolver {
        table,
        imports,
        scopes,
        current: root,
        interface: ModuleInterface::default(),
    };

    for (&name, &sym) in &resolver.table.builtins {
        resolver.scopes[root].names.insert(name.to_string(), sym);
    }

    let ast = resolver.resolve_stmts(stmts)?;
    Ok(Resolved {
        ast,
        interface: resolver.interface,
    })
}

struct Resolver<'t> {
    table: &'t mut SymbolTable,
    imports: &'t HashMap<PathBuf, Rc<ModuleInterface>>,
    scopes: IndexVec<ScopeId, Scope>,
    current: ScopeId,
    interface: ModuleInterface,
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
                params,
                variants: items,
            } => {
                let sym = self.scopes[self.current]
                    .get(&name.node)
                    .unwrap_or_ice(name.loc, "enum was not hoisted correctly");
                let params = params.iter().map(|_| TypeVar::fresh()).collect();
                let items = items
                    .into_iter()
                    .map(|item| self.lookup_member(sym, &item))
                    .collect::<Result<Vec<_>>>()?;

                ResolvedStmt::Enum {
                    name: sym,
                    params,
                    items,
                }
            }
            SourceStmt::Struct {
                name,
                params,
                fields,
            } => {
                let sym = self.scopes[self.current]
                    .get(&name.node)
                    .unwrap_or_ice(name.loc, "struct was not hoisted correctly");
                let mut vars: HashMap<String, TypeVar> = params
                    .iter()
                    .map(|param| (param.node.clone(), TypeVar::fresh()))
                    .collect();
                let mut resolved_fields = Vec::with_capacity(fields.len());
                for (field, ty) in fields {
                    let field = self.lookup_member(sym, &field)?;
                    let type_loc = ty.loc;
                    let ty = self.resolve_type(ty, &mut vars, false)?.at(type_loc);
                    resolved_fields.push((field, ty));
                }
                let params = params
                    .iter()
                    .map(|param| vars[&param.node].clone())
                    .collect();

                ResolvedStmt::Struct {
                    name: sym,
                    params,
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
                match self.table.info[&sym].kind {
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
            SourceExpr::Call { function, arg } => {
                let function = self.resolve_expr(*function)?;
                let is_assert = matches!(
                    &function.node,
                    ResolvedExpr::Ident(sym)
                        if self.table.intrinsics.get(&Intrinsic::Assert) == Some(sym)
                );

                if is_assert {
                    let source = format!("{}", crate::parser::Pretty(&arg.node));
                    let condition = self.resolve_expr(*arg)?;
                    let print = ResolvedExpr::Call {
                        function: Box::new(
                            ResolvedExpr::Ident(self.table.intrinsics[&Intrinsic::Println]).at(loc),
                        ),
                        arg: Box::new(
                            ResolvedExpr::Lit(Lit::Str(format!("assertion failed: {source}")))
                                .at(loc),
                        ),
                    }
                    .at(loc);
                    let exit = ResolvedExpr::Call {
                        function: Box::new(
                            ResolvedExpr::Ident(self.table.intrinsics[&Intrinsic::Exit]).at(loc),
                        ),
                        arg: Box::new(ResolvedExpr::Lit(Lit::Int(1)).at(loc)),
                    }
                    .at(loc);
                    ResolvedExpr::If {
                        branches: vec![(condition, ResolvedExpr::Lit(Lit::Unit).at(loc))],
                        otherwise: Box::new(
                            ResolvedExpr::Block {
                                stmts: vec![ResolvedStmt::Expr(print.node).at(loc)],
                                result: Box::new(exit),
                            }
                            .at(loc),
                        ),
                    }
                } else {
                    ResolvedExpr::Call {
                        function: Box::new(function),
                        arg: Box::new(self.resolve_expr(*arg)?),
                    }
                }
            }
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
            SourceExpr::StructLit { path, fields } => {
                let owner = self.resolve_type_path(&path, loc)?;
                if !matches!(self.table.info[&owner].kind, Symbol::Struct { .. }) {
                    return err!(
                        ErrorKind::UnsupportedExpr,
                        loc,
                        format!(
                            "Expected `{}` to be a struct, found {}",
                            display_path(&path),
                            self.table.info[&owner].kind.describe()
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
            SourceExpr::Path { path } => self.resolve_path(&path, loc)?,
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
                    self.hoist_use(&path.node, name.as_ref(), *public, at_root, stmt.loc)?;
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
                    let sym = self.define(name, Symbol::Function)?;
                    if at_root {
                        self.interface.items.insert(name.node.clone(), sym);
                    }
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
                SourceStmt::Enum {
                    name,
                    params,
                    variants,
                } => {
                    check_unique_params(params)?;
                    let owner = self.define(
                        name,
                        Symbol::Enum {
                            arity: params.len(),
                        },
                    )?;
                    if at_root {
                        self.interface.items.insert(name.node.clone(), owner);
                    }
                    for (tag, variant) in variants.iter().enumerate() {
                        let tag = u32::try_from(tag)
                            .unwrap_or_ice(name.loc, "enum has more variants than fit in u32");
                        self.define_member(owner, variant, Symbol::Variant { tag })?;
                    }
                }
                SourceStmt::Struct {
                    name,
                    params,
                    fields,
                } => {
                    check_unique_params(params)?;
                    let owner = self.define(
                        name,
                        Symbol::Struct {
                            arity: params.len(),
                        },
                    )?;
                    if at_root {
                        self.interface.items.insert(name.node.clone(), owner);
                    }
                    for (field, _) in fields {
                        self.define_member(owner, field, Symbol::Field)?;
                    }
                }
                SourceStmt::Expr(_) | SourceStmt::Impure(_) => {}
            }
        }

        for (name, decl) in &declared {
            match self.scopes[self.current].get(name) {
                Some(id) if matches!(self.table.info[&id].kind, Symbol::Function) => {}
                Some(id) => {
                    return err!(
                        ErrorKind::DuplicateName,
                        decl.loc,
                        format!(
                            "`{}` is declared as a function but defined as a {}",
                            name,
                            self.table.info[&id].kind.describe()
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

    fn hoist_use(
        &mut self,
        path: &PathBuf,
        name: Option<&Located<String>>,
        public: bool,
        at_root: bool,
        loc: Loc,
    ) -> Result<()> {
        if !at_root {
            return err!(
                ErrorKind::UnsupportedExpr,
                loc,
                "`use` is only allowed at module level"
            );
        }
        let interface = self
            .imports
            .get(path)
            .cloned()
            .unwrap_or_ice(loc, "an import was resolved before its module was loaded");
        if let Some(name) = name {
            self.define(
                name,
                Symbol::Module {
                    interface: interface.clone(),
                },
            )?;
            if public {
                self.interface.modules.insert(name.node.clone(), interface);
            }
        } else {
            self.import_glob(&interface, public, loc)?;
        }
        Ok(())
    }

    fn resolve_path(&self, path: &[Located<String>], loc: Loc) -> Result<ResolvedExpr> {
        let (sym, rest) = self.resolve_prefix(path, loc)?;
        self.value_from_symbol(sym, rest, loc)
    }

    fn resolve_prefix<'p>(
        &self,
        path: &'p [Located<String>],
        loc: Loc,
    ) -> Result<(SymbolId, &'p [Located<String>])> {
        let (head, rest) = path
            .split_first()
            .unwrap_or_ice(loc, "a path must have at least one segment");
        let sym = self.lookup(head)?;

        let Symbol::Module { interface, .. } = &self.table.info[&sym].kind else {
            return Ok((sym, rest));
        };

        let mut interface = interface.as_ref();
        for (index, segment) in rest.iter().enumerate() {
            if let Some(module) = interface.modules.get(&segment.node) {
                interface = module.as_ref();
                continue;
            }
            if let Some(&item) = interface.items.get(&segment.node) {
                return Ok((item, &rest[index + 1..]));
            }
            return err!(
                ErrorKind::InvalidIdentifier,
                segment.loc,
                format!(
                    "`{}` is not a public item or submodule",
                    display_path(&path[..=index + 1])
                )
            );
        }

        err!(
            ErrorKind::UnsupportedExpr,
            loc,
            format!("Expected a value, found module `{}`", display_path(path))
        )
    }

    fn value_from_symbol(
        &self,
        sym: SymbolId,
        rest: &[Located<String>],
        loc: Loc,
    ) -> Result<ResolvedExpr> {
        match &self.table.info[&sym].kind {
            Symbol::Function | Symbol::Param => {
                let mut object = ResolvedExpr::Ident(sym).at(loc);
                for field in rest {
                    object = ResolvedExpr::Field {
                        object: Box::new(object),
                        field: field.clone(),
                    }
                    .at(loc.merge(field.loc));
                }
                Ok(object.node)
            }
            Symbol::Enum { .. } => {
                let Some((variant, extra)) = rest.split_first() else {
                    return err!(
                        ErrorKind::UnsupportedExpr,
                        loc,
                        format!(
                            "Expected a value, found enum `{}`",
                            self.table.names[sym].node
                        )
                    );
                };
                if !extra.is_empty() {
                    return err!(
                        ErrorKind::UnsupportedExpr,
                        extra[0].loc,
                        "Nested enum paths are not supported"
                    );
                }
                let variant = self.lookup_member(sym, variant)?;
                Ok(ResolvedExpr::Ctor {
                    owner: sym,
                    variant,
                    tag: self.variant_tag(variant),
                })
            }
            other => err!(
                ErrorKind::UnsupportedExpr,
                loc,
                format!(
                    "Expected a value, found {} `{}`",
                    other.describe(),
                    self.table.names[sym].node
                )
            ),
        }
    }

    fn variant_tag(&self, variant: SymbolId) -> u32 {
        match &self.table.info[&variant].kind {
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
            SourcePat::Ctor { path } => self.resolve_ctor_pattern(&path, loc)?,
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

    fn resolve_ctor_pattern(&self, path: &[Located<String>], loc: Loc) -> Result<Pat> {
        let Some(first) = path.first() else {
            return err!(
                ErrorKind::UnsupportedExpr,
                loc,
                "a constructor pattern must have at least one segment"
            );
        };
        if path.len() == 1 {
            return err!(
                ErrorKind::UnsupportedExpr,
                loc,
                format!(
                    "Constructor pattern `{}` must be qualified with its enum, e.g. `Color.{}`",
                    first.node, first.node
                )
            );
        }

        let (owner, rest) = self.resolve_prefix(path, loc)?;
        if !matches!(self.table.info[&owner].kind, Symbol::Enum { .. }) {
            return err!(
                ErrorKind::UnsupportedExpr,
                loc,
                format!(
                    "Expected `{}` to be an enum, found {}",
                    display_path(&path[..path.len() - rest.len()]),
                    self.table.info[&owner].kind.describe()
                )
            );
        }
        let [variant] = rest else {
            return err!(
                ErrorKind::UnsupportedExpr,
                rest.first().map_or(loc, |segment| segment.loc),
                format!(
                    "Expected a single variant after enum `{}`",
                    self.table.names[owner].node
                )
            );
        };

        let variant = self.lookup_member(owner, variant)?;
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
            let id = self.insert(name.node.clone(), Symbol::Param, name.loc);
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

    fn insert(&mut self, name: String, kind: Symbol, loc: Loc) -> SymbolId {
        let scope = self.current;
        let id = self.table.insert(name.clone(), kind, loc);
        self.scopes[scope].names.insert(name, id);
        id
    }

    fn define_member(
        &mut self,
        owner: SymbolId,
        name: &Located<String>,
        kind: Symbol,
    ) -> Result<SymbolId> {
        if self.table.info[&owner].members.contains_key(&name.node) {
            return err!(
                ErrorKind::DuplicateName,
                name.loc,
                format!(
                    "`{}` is already defined in `{}`",
                    name.node, self.table.names[owner].node
                )
            );
        }
        let id = self.table.insert(name.node.clone(), kind, name.loc);
        self.table
            .info
            .get_mut(&owner)
            .unwrap_or_ice(name.loc, "member owner was not hoisted correctly")
            .members
            .insert(name.node.clone(), id);
        Ok(id)
    }

    fn lookup_member(&self, owner: SymbolId, name: &Located<String>) -> Result<SymbolId> {
        match self.table.info[&owner].members.get(&name.node).copied() {
            Some(member) => Ok(member),
            None => err!(
                ErrorKind::InvalidIdentifier,
                name.loc,
                format!(
                    "`{}` has no member `{}`",
                    self.table.names[owner].node, name.node
                )
            ),
        }
    }

    fn import_glob(&mut self, interface: &ModuleInterface, public: bool, loc: Loc) -> Result<()> {
        for (name, &sym) in &interface.items {
            self.bind(name.clone().at(loc), sym)?;
            if public {
                self.interface.items.insert(name.clone(), sym);
            }
        }
        for (name, module) in &interface.modules {
            if let Some(existing) = self.scopes[self.current].get(name) {
                let same = match &self.table.info[&existing].kind {
                    Symbol::Module { interface } => Rc::ptr_eq(interface, module),
                    _ => false,
                };
                if !same {
                    return err!(
                        ErrorKind::DuplicateName,
                        loc,
                        format!("`{name}` is already defined in this scope")
                    );
                }
            } else {
                self.define(
                    &name.clone().at(loc),
                    Symbol::Module {
                        interface: module.clone(),
                    },
                )?;
            }
            if public {
                self.interface.modules.insert(name.clone(), module.clone());
            }
        }
        Ok(())
    }

    fn bind(&mut self, name: Located<String>, sym: SymbolId) -> Result<()> {
        if let Some(existing) = self.scopes[self.current].get(&name.node) {
            if existing == sym {
                return Ok(());
            }
            return err!(
                ErrorKind::DuplicateName,
                name.loc,
                format!("`{}` is already defined in this scope", name.node)
            );
        }
        self.scopes[self.current].names.insert(name.node, sym);
        Ok(())
    }

    fn define(&mut self, name: &Located<String>, kind: Symbol) -> Result<SymbolId> {
        if let Some(existing) = self.scopes[self.current].get(&name.node) {
            let hint = match (&self.table.info[&existing].kind, &kind) {
                (Symbol::Function, Symbol::Function) => " (clauses of a function must be adjacent)",
                _ => "",
            };
            return err!(
                ErrorKind::DuplicateName,
                name.loc,
                format!("`{}` is already defined in this scope{hint}", name.node)
            );
        }
        Ok(self.insert(name.node.clone(), kind, name.loc))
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

    fn resolve_type_path(&self, path: &[Located<String>], loc: Loc) -> Result<SymbolId> {
        let (sym, rest) = self.resolve_prefix(path, loc)?;
        if let Some(extra) = rest.first() {
            return err!(
                ErrorKind::UnsupportedExpr,
                extra.loc,
                format!(
                    "Unexpected `{}` after type `{}`",
                    extra.node, self.table.names[sym].node
                )
            );
        }
        match self.table.info[&sym].kind {
            Symbol::BuiltinType(_) | Symbol::Enum { .. } | Symbol::Struct { .. } => Ok(sym),
            ref other => err!(
                ErrorKind::InvalidIdentifier,
                loc,
                format!(
                    "Expected a type, found {} `{}`",
                    other.describe(),
                    display_path(path)
                )
            ),
        }
    }

    fn resolve_type(
        &self,
        ty: Located<SourceType>,
        vars: &mut HashMap<String, TypeVar>,
        allow_implicit_vars: bool,
    ) -> Result<Type> {
        let loc = ty.loc;
        match ty.node {
            SourceType::Named { path, args } => {
                let sym = self.resolve_type_path(&path, loc)?;
                let args = args
                    .into_iter()
                    .map(|arg| self.resolve_type(arg, vars, allow_implicit_vars))
                    .collect::<Result<Vec<_>>>()?;
                self.named_type(sym, args, loc)
            }
            SourceType::Unit => Ok(Type::Unit),
            SourceType::Var(name) => {
                if !allow_implicit_vars && !vars.contains_key(&name.node) {
                    return err!(
                        ErrorKind::InvalidIdentifier,
                        name.loc,
                        format!(
                            "Unknown type variable `{}`; declare it after the type name",
                            name.node
                        )
                    );
                }
                let var = vars
                    .entry(name.node)
                    .or_insert_with(TypeVar::fresh)
                    .clone();
                Ok(Type::Var(var))
            }
            SourceType::List(elements) => Ok(Type::List {
                elements: Box::new(self.resolve_type(*elements, vars, allow_implicit_vars)?),
            }),
            SourceType::Arrow { param, ret } => Ok(Type::Arrow {
                param: Box::new(self.resolve_type(*param, vars, allow_implicit_vars)?),
                ret: Box::new(self.resolve_type(*ret, vars, allow_implicit_vars)?),
            }),
        }
    }

    fn named_type(&self, sym: SymbolId, args: Vec<Type>, loc: Loc) -> Result<Type> {
        let name = &self.table.names[sym].node;
        match self.table.info[&sym].kind {
            Symbol::BuiltinType(builtin) => {
                if args.is_empty() {
                    Ok(builtin.to_type())
                } else {
                    err!(
                        ErrorKind::InvalidArguments,
                        loc,
                        format!("`{name}` does not take type arguments")
                    )
                }
            }
            Symbol::Enum { arity } | Symbol::Struct { arity } => {
                if args.len() == arity {
                    Ok(Type::Named(sym, args))
                } else {
                    err!(
                        ErrorKind::InvalidArguments,
                        loc,
                        format!(
                            "`{name}` expects {arity} type argument{}, found {}",
                            if arity == 1 { "" } else { "s" },
                            args.len()
                        )
                    )
                }
            }
            _ => unreachable!("resolve_type_path only returns types"),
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
                self.resolve_type(param, &mut vars, true)
                    .map(|ty| ty.at(loc))
            })
            .collect::<Result<Vec<_>>>()?;
        let ret_loc = sig.node.ret.loc;
        let ret = self
            .resolve_type(sig.node.ret, &mut vars, true)?
            .at(ret_loc);
        Ok(Signature { params, ret }.at(loc))
    }
}

fn display_path(path: &[Located<String>]) -> String {
    path.iter()
        .map(|segment| segment.node.as_str())
        .collect::<Vec<_>>()
        .join(".")
}

fn check_unique_params(params: &[Located<String>]) -> Result<()> {
    let mut seen = HashSet::new();
    for param in params {
        if !seen.insert(&param.node) {
            return err!(
                ErrorKind::DuplicateName,
                param.loc,
                format!("Type parameter `{}` is declared more than once", param.node)
            );
        }
    }
    Ok(())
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
