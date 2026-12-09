mod emit;

pub use emit::compile_to_executable;
use oxc_index::IndexVec;

use crate::{
    diagnostics::{ErrorKind, Result, UnwrapOrIce},
    error, ice,
    model::{BinOp, Lit, Loc, Located, Pat, Type, TypeDef, TypeDefs, TypeVar, UnaryOp},
    monomorphizer::{
        ConcreteSignature, Instance, LocalKey, MonoExpr, MonoExprKind, MonoFunction,
        MonoLocalFunction, MonoStmt, MonoType,
    },
    resolver::SymbolId,
};
use inkwell::{
    AddressSpace,
    builder::Builder,
    context::Context,
    module::{Linkage, Module},
    types::{BasicMetadataTypeEnum, BasicType as _, BasicTypeEnum},
    values::{
        BasicMetadataValueEnum, BasicValue, BasicValueEnum, FunctionValue, PointerValue,
        StructValue,
    },
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
};

pub fn codegen<'ctx>(
    ctx: &'ctx Context,
    module_name: &str,
    symbols: &IndexVec<SymbolId, Located<String>>,
    type_defs: &TypeDefs,
    stmts: Vec<Located<MonoStmt>>,
) -> Result<Module<'ctx>> {
    let mut cg = Codegen::new(ctx, module_name, symbols, type_defs);
    cg.codegen_program(stmts)?;
    Ok(cg.into_module())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum VarKey {
    Value(SymbolId),
    Local(LocalKey),
    Param(usize),
}

struct LocalClosure<'ctx> {
    entry: FunctionValue<'ctx>,
    env: PointerValue<'ctx>,
    keys: Vec<VarKey>,
    peers: Vec<bool>,
    body: Located<MonoExpr>,
}

struct Codegen<'sym, 'ctx> {
    ctx: &'ctx Context,
    symbols: &'sym IndexVec<SymbolId, Located<String>>,
    type_defs: &'sym TypeDefs,
    module: Module<'ctx>,
    builder: Builder<'ctx>,
    vars: HashMap<VarKey, PointerValue<'ctx>>,
    list_printers: HashMap<MonoType, FunctionValue<'ctx>>,
    eq_in_progress: RefCell<HashSet<MonoType>>,
    current_fn: FunctionValue<'ctx>,
    str_st: BasicTypeEnum<'ctx>,
    cons_st: BasicTypeEnum<'ctx>,
    clo_st: BasicTypeEnum<'ctx>,
    thunk_st: BasicTypeEnum<'ctx>,
    entry_counter: u64,
    param_offset: usize,
}

impl<'sym, 'ctx> Codegen<'sym, 'ctx> {
    fn new(
        ctx: &'ctx Context,
        module_name: &str,
        symbols: &'sym IndexVec<SymbolId, Located<String>>,
        type_defs: &'sym TypeDefs,
    ) -> Self {
        let module = ctx.create_module(module_name);
        let builder = ctx.create_builder();

        let fn_main = module.add_function("main", ctx.i32_type().fn_type(&[], false), None);
        let entry = ctx.append_basic_block(fn_main, "entry");
        builder.position_at_end(entry);

        let str_st = ctx
            .struct_type(
                &[
                    ctx.i64_type().into(),
                    ctx.ptr_type(AddressSpace::default()).into(),
                ],
                false,
            )
            .into();

        let ptr_type = ctx.ptr_type(AddressSpace::default()).into();
        let cons_st = ctx.struct_type(&[ptr_type, ptr_type], false).into();
        let clo_st = ctx.struct_type(&[ptr_type, ptr_type], false).into();
        let thunk_st = ctx
            .struct_type(&[ptr_type, ptr_type, ctx.i8_type().into(), ptr_type], false)
            .into();

        let cg = Codegen {
            ctx,
            symbols,
            type_defs,
            module,
            builder,
            vars: HashMap::new(),
            list_printers: HashMap::new(),
            eq_in_progress: RefCell::new(HashSet::new()),
            current_fn: fn_main,
            str_st,
            cons_st,
            clo_st,
            thunk_st,
            entry_counter: 0,
            param_offset: 0,
        };
        cg.declare_runtime_functions();
        cg
    }

    fn codegen_program(&mut self, stmts: Vec<Located<MonoStmt>>) -> Result<()> {
        let gc_init = self.get_runtime_function("gc_init", Loc::zero());
        self.builder
            .build_call(gc_init, &[], "")
            .unwrap_or_ice(Loc::zero(), "build_call failed");

        for stmt in &stmts {
            self.declare_functions(stmt)?;
        }
        for stmt in stmts {
            self.codegen_stmt(&stmt)?;
        }
        Ok(())
    }

    fn declare_functions(&self, stmt: &Located<MonoStmt>) -> Result<()> {
        match &stmt.node {
            MonoStmt::Expr(_) | MonoStmt::LocalFunction(_) => (),
            MonoStmt::Function(f) => {
                let ptr_type = self.ctx.ptr_type(AddressSpace::default());
                let param_types: Vec<_> = f.sig.params.iter().map(|_| ptr_type.into()).collect();
                let fn_type = ptr_type.fn_type(&param_types, false);

                self.module.add_function(
                    &self.mangle(f.sym, &f.sig.params, &f.sig.ret),
                    fn_type,
                    None,
                );
            }
            MonoStmt::Block(stmts) => {
                for s in stmts {
                    self.declare_functions(s)?;
                }
            }
        }
        Ok(())
    }

    fn codegen_stmt(&mut self, stmt: &Located<MonoStmt>) -> Result<()> {
        match &stmt.node {
            MonoStmt::Expr(expr) => {
                self.codegen_expr(&Located {
                    node: expr.clone(),
                    loc: stmt.loc,
                })?;
            }

            MonoStmt::Function(MonoFunction { sym, body, sig }) => {
                self.codegen_function_body(*sym, &sig.params, &sig.ret, body, stmt.loc)?;
            }

            // The enclosing block creates and emits this.
            MonoStmt::LocalFunction(_) => {}

            MonoStmt::Block(stmts) => {
                self.codegen_stmt_block(stmts)?;
            }
        }
        Ok(())
    }

    fn codegen_block(
        &mut self,
        stmts: &[Located<MonoStmt>],
        result: &Located<MonoExpr>,
    ) -> Result<BasicValueEnum<'ctx>> {
        self.codegen_stmt_block(stmts)?;
        self.codegen_expr(result)
    }

    fn codegen_stmt_block(&mut self, stmts: &[Located<MonoStmt>]) -> Result<()> {
        let defs: Vec<&MonoLocalFunction> = stmts
            .iter()
            .filter_map(|stmt| match &stmt.node {
                MonoStmt::LocalFunction(f) => Some(f),
                _ => None,
            })
            .collect();

        let loc = stmts.first().map_or(Loc::zero(), |s| s.loc);

        if !defs.is_empty() {
            self.codegen_local_functions(&defs, loc)?;
        }

        for stmt in stmts {
            if !matches!(stmt.node, MonoStmt::LocalFunction(_)) {
                self.codegen_stmt(stmt)?;
            }
        }

        Ok(())
    }

    fn codegen_local_functions(&mut self, defs: &[&MonoLocalFunction], loc: Loc) -> Result<()> {
        let block_scopes: HashSet<u32> = defs.iter().map(|f| f.scope_instance).collect();
        let ptr_type = self.ctx.ptr_type(AddressSpace::default());
        let mut closures = Vec::new();

        for def in defs {
            for (instance, inst) in def.instances.iter().enumerate() {
                let key = LocalKey {
                    sym: def.sym,
                    scope_instance: def.scope_instance,
                    specialization: u32::try_from(instance)
                        .unwrap_or_ice(loc, "too many local instances"),
                };

                let mut free = Vec::new();
                collect_free_vars(
                    &inst.body.node,
                    &param_bound(inst.sig.params.len()),
                    &HashSet::new(),
                    &mut free,
                    &mut HashSet::new(),
                );

                let mut keys = Vec::with_capacity(free.len());
                let mut values = Vec::with_capacity(free.len());
                let mut peers = Vec::with_capacity(free.len());

                for (var, ty) in free {
                    let (value, is_peer) = match var {
                        VarKey::Local(peer) if block_scopes.contains(&peer.scope_instance) => {
                            (ptr_type.const_null().into(), true)
                        }
                        _ => (self.load_thunk(var, &ty, loc), false),
                    };
                    values.push(value);
                    keys.push(var);
                    peers.push(is_peer);
                }

                let env = self.build_env(&values, loc);
                let entry = self.declare_local_entry(&key, &inst.sig);
                let thunk = if inst.sig.params.is_empty() {
                    let wrapper = self.local_thunk_entry(entry, loc);
                    self.make_thunk(wrapper, env, loc)
                } else {
                    let closure_entry = self.local_closure_entry(entry, &inst.sig, loc);
                    let closure = self.build_closure(
                        closure_entry.as_global_value().as_pointer_value(),
                        env,
                        loc,
                    );
                    self.make_value_thunk(closure, &arrow_type(&inst.sig), loc)
                };
                let slot = self.build_entry_alloca(
                    &format!("local{}_{}", key.scope_instance, key.sym.index()),
                    ptr_type.into(),
                    loc,
                );
                self.builder
                    .build_store(slot, thunk)
                    .unwrap_or_ice(loc, "build_store failed");
                self.vars.insert(VarKey::Local(key), slot);

                closures.push(LocalClosure {
                    entry,
                    env,
                    keys,
                    peers,
                    body: inst.body.clone(),
                });
            }
        }

        for closure in &closures {
            let env_types = vec![ptr_type.into(); closure.keys.len()];
            let env_type = self.ctx.struct_type(&env_types, false);
            for (index, (key, is_peer)) in closure.keys.iter().zip(&closure.peers).enumerate() {
                if !is_peer {
                    continue;
                }
                let VarKey::Local(peer) = key else {
                    unreachable!("only local closures are marked as peers");
                };
                let slot = self.vars[&VarKey::Local(*peer)];
                let value = self
                    .builder
                    .build_load(ptr_type, slot, "peer")
                    .unwrap_or_ice(loc, "build_load failed");
                let index = u32::try_from(index).unwrap_or_ice(loc, "environment is too large");
                let field = self
                    .builder
                    .build_struct_gep(env_type, closure.env, index, "env_peer")
                    .unwrap_or_ice(loc, "build_struct_gep failed");
                self.builder
                    .build_store(field, value)
                    .unwrap_or_ice(loc, "build_store failed");
            }
        }

        for closure in closures {
            self.codegen_local_body(&closure, loc)?;
        }

        Ok(())
    }

    fn local_thunk_entry(&mut self, entry: FunctionValue<'ctx>, loc: Loc) -> FunctionValue<'ctx> {
        let name = format!("{}$thunk", entry.get_name().to_string_lossy());
        self.build_forcing_thunk(&name, loc, |this, env| {
            this.builder
                .build_call(entry, &[env.into()], "call")
                .unwrap_or_ice(loc, "build_call failed")
                .try_as_basic_value()
                .unwrap_basic()
                .into_pointer_value()
        })
    }

    /// Forces the thunk returned by `compute` to prevent double-thunking.
    fn build_forcing_thunk(
        &mut self,
        name: &str,
        loc: Loc,
        compute: impl FnOnce(&mut Self, PointerValue<'ctx>) -> PointerValue<'ctx>,
    ) -> FunctionValue<'ctx> {
        if let Some(function) = self.module.get_function(name) {
            return function;
        }

        let ptr_type = self.ctx.ptr_type(AddressSpace::default());
        let thunk =
            self.module
                .add_function(name, ptr_type.fn_type(&[ptr_type.into()], false), None);

        let saved_fn = self.current_fn;
        let saved_offset = self.param_offset;
        let saved_block = self.builder.get_insert_block();
        self.current_fn = thunk;
        self.param_offset = 0;
        self.builder
            .position_at_end(self.ctx.append_basic_block(thunk, "entry"));

        let env = thunk
            .get_nth_param(0)
            .unwrap_or_ice(loc, "thunk has no environment parameter")
            .into_pointer_value();
        let value = compute(self, env);
        let value = self.force_boxed(value, loc);
        self.builder
            .build_return(Some(&value))
            .unwrap_or_ice(loc, "build_return failed");

        self.current_fn = saved_fn;
        self.param_offset = saved_offset;
        if let Some(bb) = saved_block {
            self.builder.position_at_end(bb);
        }
        thunk
    }

    fn declare_local_entry(
        &self,
        key: &LocalKey,
        sig: &crate::monomorphizer::ConcreteSignature,
    ) -> FunctionValue<'ctx> {
        let name = format!(
            "{}#{}@local{}.{}",
            self.symbol_name(key.sym),
            key.sym.index(),
            key.scope_instance,
            key.specialization
        );
        if let Some(function) = self.module.get_function(&name) {
            return function;
        }

        let ptr_type = self.ctx.ptr_type(AddressSpace::default());
        let mut params: Vec<BasicMetadataTypeEnum<'ctx>> = vec![ptr_type.into()];
        params.extend(
            sig.params
                .iter()
                .map(|_| BasicMetadataTypeEnum::from(ptr_type)),
        );
        self.module
            .add_function(&name, ptr_type.fn_type(&params, false), None)
    }

    fn local_closure_entry(
        &mut self,
        entry: FunctionValue<'ctx>,
        sig: &crate::monomorphizer::ConcreteSignature,
        loc: Loc,
    ) -> FunctionValue<'ctx> {
        if sig.params.is_empty() {
            return entry;
        }

        let fn_type = arrow_type(sig);
        let name = format!("{}$clo", entry.get_name().to_string_lossy());
        let (params, _) = arrow_parts(&fn_type);
        if let Some(function) = self.module.get_function(&name) {
            return function;
        }

        let arity = sig.params.len();
        self.build_closure_entry(&name, &params, loc, |this, env, args| {
            let mut call_args: Vec<BasicMetadataValueEnum<'ctx>> = vec![env.into()];
            call_args.extend(
                args[..arity]
                    .iter()
                    .map(|&v| BasicMetadataValueEnum::from(v)),
            );
            let result = this
                .builder
                .build_call(entry, &call_args, "fwd")
                .unwrap_or_ice(loc, "build_call failed")
                .try_as_basic_value()
                .unwrap_basic();

            if params.len() > arity {
                let rest_type = ret_after(&fn_type, arity);
                let clo = this.force(result, rest_type, loc);
                this.apply_curried(clo, rest_type, &args[arity..], loc)
            } else {
                result
            }
        })
    }

    fn codegen_local_body(&mut self, closure: &LocalClosure<'ctx>, loc: Loc) -> Result<()> {
        let ptr_type = self.ctx.ptr_type(AddressSpace::default());
        let saved_vars = std::mem::take(&mut self.vars);
        let saved_fn = self.current_fn;
        let saved_block = self.builder.get_insert_block();
        let saved_offset = self.param_offset;

        self.current_fn = closure.entry;
        self.param_offset = 1;
        self.builder
            .position_at_end(self.ctx.append_basic_block(closure.entry, "entry"));

        let env = closure
            .entry
            .get_nth_param(0)
            .unwrap_or_ice(loc, "local function has no environment parameter")
            .into_pointer_value();
        let env_types = vec![ptr_type.into(); closure.keys.len()];
        let loaded = self.load_env(env, &env_types, loc);
        for (key, value) in closure.keys.iter().zip(loaded) {
            let slot = self.build_entry_alloca("captured", ptr_type.into(), loc);
            self.builder
                .build_store(slot, value)
                .unwrap_or_ice(loc, "build_store failed");
            self.vars.insert(*key, slot);
        }

        let ret_val = self.codegen_lazy_expr(&closure.body)?;
        self.build_return_if_unterminated(Some(&ret_val), loc);

        self.vars = saved_vars;
        self.current_fn = saved_fn;
        self.param_offset = saved_offset;
        if let Some(bb) = saved_block {
            self.builder.position_at_end(bb);
        }
        Ok(())
    }

    fn codegen_function_body(
        &mut self,
        sym: SymbolId,
        args: &[MonoType],
        ret: &MonoType,
        body: &Located<MonoExpr>,
        loc: Loc,
    ) -> Result<()> {
        let func_val = self
            .module
            .get_function(&self.mangle(sym, args, ret))
            .unwrap_or_ice(
                loc,
                "function should have been declared in the first codegen pass",
            );

        let saved_vars = std::mem::take(&mut self.vars);
        let saved_fn = self.current_fn;
        let saved_block = self.builder.get_insert_block();

        self.current_fn = func_val;
        let entry = self.ctx.append_basic_block(func_val, "entry");
        self.builder.position_at_end(entry);

        let ret_val = self.codegen_lazy_expr(body)?;
        self.build_return_if_unterminated(Some(&ret_val), loc);

        self.vars = saved_vars;
        self.current_fn = saved_fn;
        if let Some(bb) = saved_block {
            self.builder.position_at_end(bb);
        }
        Ok(())
    }

    pub fn codegen_expr(&mut self, expr: &Located<MonoExpr>) -> Result<BasicValueEnum<'ctx>> {
        let Located {
            node: MonoExpr { kind, ty },
            loc,
        } = expr;
        match kind {
            MonoExprKind::Lit(v) => self.codegen_literal(v, *loc),
            MonoExprKind::Ident(sym) => Ok(self.codegen_ident(*sym, ty, *loc)),
            MonoExprKind::LocalRef(key) => {
                let thunk = self.load_thunk(VarKey::Local(*key), ty, *loc);
                Ok(self.force(thunk, ty, *loc))
            }
            MonoExprKind::Instance(instance) => {
                let thunk = self.codegen_instance_thunk(instance, ty, *loc);
                Ok(self.force(thunk, ty, *loc))
            }
            MonoExprKind::Param(i) => {
                let thunk = self.param_thunk(*i, *loc);
                Ok(self.force(thunk, ty, *loc))
            }
            MonoExprKind::LetIn {
                let_sym: let_name,
                let_value,
                in_body,
            } => self.codegen_let(*let_name, let_value, in_body, *loc),
            MonoExprKind::Unary { op, expr } => {
                let val = self.codegen_expr(expr)?;
                Ok(self.codegen_unary_op(*op, val, &expr.node.ty, *loc))
            }
            MonoExprKind::Binary { left, op, right } => {
                let lval = self.codegen_expr(left)?;
                let rval = self.codegen_expr(right)?;
                self.codegen_binary_op(*op, lval, rval, &left.node.ty, *loc)
            }
            MonoExprKind::Call { function, args } => {
                let thunk = self.codegen_call_thunk(function, args, *loc)?;
                Ok(self.force(thunk, ty, *loc))
            }
            MonoExprKind::If {
                branches,
                otherwise,
            } => self.codegen_branches(branches, Some(otherwise), ty, *loc),
            MonoExprKind::ExhaustiveMatch { branches } => {
                self.codegen_branches(branches, None, ty, *loc)
            }
            MonoExprKind::List { elements } => self.codegen_list_literal(elements, ty, *loc),
            MonoExprKind::StructLit { fields } => self.codegen_struct_literal(fields, *loc),
            MonoExprKind::Ctor { tag } => Ok(self.codegen_ctor(*tag, *loc)),
            MonoExprKind::Field { object, index } => self.codegen_field(object, *index, ty, *loc),
            MonoExprKind::IsTag { expr, tag } => self.codegen_is_tag(expr, *tag, *loc),
            MonoExprKind::Block { stmts, result } => self.codegen_block(stmts, result),
            MonoExprKind::IsNil(expr) => self.codegen_is_nil(expr, *loc),
            MonoExprKind::Head(expr) => {
                let list = self.codegen_expr(expr)?.into_pointer_value();
                let thunk = self.load_list_head(list, *loc);
                Ok(self.force(thunk, ty, *loc))
            }
            MonoExprKind::Tail(expr) => {
                let list = self.codegen_expr(expr)?.into_pointer_value();
                let thunk = self.load_list_tail(list, *loc);
                Ok(self.force(thunk, ty, *loc))
            }
            MonoExprKind::Lambda { pattern, body } => self.codegen_lambda(pattern, body, ty, *loc),
            MonoExprKind::Cons { head, tail } => self.codegen_cons_intrinsic(head, tail, *loc),
            MonoExprKind::Print { value, newline } => {
                self.codegen_print_intrinsic(value, *newline, *loc)
            }
            MonoExprKind::Readln => Ok(self.codegen_readln_intrinsic(*loc)),
            MonoExprKind::Readfile(path) => self.codegen_readfile_intrinsic(path, *loc),
            MonoExprKind::Sleep { seconds } => self.codegen_sleep_intrinsic(seconds, *loc),
            MonoExprKind::Exit(code) => self.codegen_exit_intrinsic(code, *loc),
            MonoExprKind::Len(value) => self.codegen_len_intrinsic(value, *loc),
            MonoExprKind::Slice { value, start, end } => {
                self.codegen_slice_intrinsic(value, start, end, *loc)
            }
            MonoExprKind::Split { value, delim } => {
                self.codegen_split_intrinsic(value, delim, *loc)
            }
            MonoExprKind::StrToInt(value) => self.codegen_str_to_int_intrinsic(value, *loc),
            MonoExprKind::IntToStr(value) => self.codegen_int_to_str_intrinsic(value, *loc),
        }
    }

    fn codegen_lazy_expr(&mut self, expr: &Located<MonoExpr>) -> Result<BasicValueEnum<'ctx>> {
        let Located {
            node: MonoExpr { kind, ty },
            loc,
        } = expr;
        match kind {
            MonoExprKind::Lit(value) => {
                let value = self.codegen_literal(value, *loc)?;
                Ok(self.make_value_thunk(value, ty, *loc))
            }
            MonoExprKind::Ident(sym) => Ok(self.load_thunk(VarKey::Value(*sym), ty, *loc)),
            MonoExprKind::LocalRef(key) => Ok(self.load_thunk(VarKey::Local(*key), ty, *loc)),
            MonoExprKind::Instance(instance) => Ok(self.codegen_instance_thunk(instance, ty, *loc)),
            MonoExprKind::Param(i) => Ok(self.param_thunk(*i, *loc)),
            MonoExprKind::LetIn {
                let_sym,
                let_value,
                in_body,
            } => {
                let thunk = self.codegen_lazy_expr(let_value)?;
                let slot = self.bind_thunk(*let_sym, thunk, *loc);
                self.vars.insert(VarKey::Value(*let_sym), slot);
                let result = self.codegen_lazy_expr(in_body);
                self.vars.remove(&VarKey::Value(*let_sym));
                result
            }
            MonoExprKind::Lambda { pattern, body } => {
                let value = self.codegen_lambda(pattern, body, ty, *loc)?;
                Ok(self.make_value_thunk(value, ty, *loc))
            }
            _ => self.codegen_thunk_function(expr),
        }
    }

    fn codegen_thunk_function(&mut self, expr: &Located<MonoExpr>) -> Result<BasicValueEnum<'ctx>> {
        let loc = expr.loc;
        let mut free = Vec::new();
        collect_free_vars(
            &expr.node,
            &HashSet::new(),
            &HashSet::new(),
            &mut free,
            &mut HashSet::new(),
        );

        let mut captured = Vec::with_capacity(free.len());
        for (key, ty) in &free {
            captured.push(self.load_thunk(*key, ty, loc));
        }
        let env = self.build_env(&captured, loc);
        let ptr_type = self.ctx.ptr_type(AddressSpace::default());
        let captured_types = vec![ptr_type.into(); captured.len()];

        let name = self.unique_name("thunk");
        let entry =
            self.module
                .add_function(&name, ptr_type.fn_type(&[ptr_type.into()], false), None);

        let saved_vars = std::mem::take(&mut self.vars);
        let saved_fn = self.current_fn;
        let saved_offset = self.param_offset;
        let saved_block = self.builder.get_insert_block();

        self.current_fn = entry;
        self.param_offset = 0;
        self.builder
            .position_at_end(self.ctx.append_basic_block(entry, "entry"));

        let env_arg = entry
            .get_nth_param(0)
            .unwrap_or_ice(loc, "thunk has no environment parameter")
            .into_pointer_value();
        let loaded = self.load_env(env_arg, &captured_types, loc);
        for ((key, _), value) in free.iter().zip(loaded) {
            let slot = self.build_entry_alloca("captured", ptr_type.into(), loc);
            self.builder
                .build_store(slot, value)
                .unwrap_or_ice(loc, "build_store failed");
            self.vars.insert(*key, slot);
        }

        let value = self.codegen_expr(expr)?;
        let boxed = self.box_to_ptr(value, &expr.node.ty, loc);
        self.builder
            .build_return(Some(&boxed))
            .unwrap_or_ice(loc, "build_return failed");

        self.vars = saved_vars;
        self.current_fn = saved_fn;
        self.param_offset = saved_offset;
        if let Some(bb) = saved_block {
            self.builder.position_at_end(bb);
        }

        Ok(self.make_thunk(entry, env, loc))
    }

    fn make_thunk(
        &self,
        func: FunctionValue<'ctx>,
        env: PointerValue<'ctx>,
        loc: Loc,
    ) -> BasicValueEnum<'ctx> {
        let func = func.as_global_value().as_pointer_value();
        let new = self.get_runtime_function("thunk_new", loc);
        self.builder
            .build_call(new, &[func.into(), env.into()], "thunk")
            .unwrap_or_ice(loc, "build_call failed")
            .try_as_basic_value()
            .unwrap_basic()
    }

    fn make_value_thunk(
        &self,
        value: BasicValueEnum<'ctx>,
        ty: &MonoType,
        loc: Loc,
    ) -> BasicValueEnum<'ctx> {
        let boxed = self.box_to_ptr(value, ty, loc);
        let done = self.get_runtime_function("thunk_value", loc);
        self.builder
            .build_call(done, &[boxed.into()], "done")
            .unwrap_or_ice(loc, "build_call failed")
            .try_as_basic_value()
            .unwrap_basic()
    }

    fn force(&self, thunk: BasicValueEnum<'ctx>, ty: &MonoType, loc: Loc) -> BasicValueEnum<'ctx> {
        let boxed = self.force_boxed(thunk.into_pointer_value(), loc);
        self.unbox_from_ptr(boxed, ty, loc)
    }

    fn force_boxed(&self, thunk: PointerValue<'ctx>, loc: Loc) -> PointerValue<'ctx> {
        let force = self.get_runtime_function("thunk_force", loc);
        self.builder
            .build_call(force, &[thunk.into()], "forced")
            .unwrap_or_ice(loc, "build_call failed")
            .try_as_basic_value()
            .unwrap_basic()
            .into_pointer_value()
    }

    fn codegen_literal(&self, lit: &Lit, loc: Loc) -> Result<BasicValueEnum<'ctx>> {
        Ok(match lit {
            Lit::Bool(b) => self.ctx.bool_type().const_int(u64::from(*b), false).into(),
            Lit::Float(f) => self.ctx.f64_type().const_float(*f).into(),
            Lit::Int(n) => self
                .ctx
                .i64_type()
                .const_int((*n).cast_unsigned(), true)
                .into(),
            Lit::Str(s) => {
                let bytes = s.as_bytes();
                let len = bytes.len() as u64;

                let array_type =
                    self.ctx
                        .i8_type()
                        .array_type(u32::try_from(len).map_err(|_| {
                            error!(ErrorKind::Overflow, loc, "string length exceeds u32::MAX")
                        })?);
                let array_global = self.module.add_global(array_type, None, "str_lit");
                let array_val = self.ctx.const_string(bytes, false);
                array_global.set_initializer(&array_val);
                array_global.set_constant(true);
                array_global.set_linkage(Linkage::Private);
                let data_ptr = array_global.as_pointer_value();
                let len_val = self.ctx.i64_type().const_int(len, false);
                let struct_const = self
                    .ctx
                    .const_struct(&[len_val.into(), data_ptr.into()], false);

                struct_const.into()
            }
            Lit::Unit => self.ctx.struct_type(&[], false).const_zero().into(),
        })
    }

    fn codegen_ident(&mut self, sym: SymbolId, ty: &MonoType, loc: Loc) -> BasicValueEnum<'ctx> {
        let thunk = self.load_thunk(VarKey::Value(sym), ty, loc);
        self.force(thunk, ty, loc)
    }

    fn load_thunk(&mut self, key: VarKey, ty: &MonoType, loc: Loc) -> BasicValueEnum<'ctx> {
        if let Some(&slot) = self.vars.get(&key) {
            return self
                .builder
                .build_load(self.ctx.ptr_type(AddressSpace::default()), slot, "thunk")
                .unwrap_or_ice(loc, "build_load failed");
        }

        match key {
            VarKey::Value(sym) => {
                let name = self.symbol_name(sym).to_owned();
                let f = self.module.get_function(&name).unwrap_or_ice_with(loc, || {
                    format!("`{name}` is not in scope after monomorphization")
                });
                let clo = self.function_as_closure(f, ty, loc);
                self.make_value_thunk(clo, ty, loc)
            }
            VarKey::Param(i) => self.param_thunk(i, loc),
            VarKey::Local(key) => {
                let name = self.symbol_name(key.sym);
                ice!(
                    loc,
                    "local function `{name}` is not in scope after monomorphization"
                )
            }
        }
    }

    fn param_thunk(&self, index: usize, loc: Loc) -> BasicValueEnum<'ctx> {
        if let Some(&slot) = self.vars.get(&VarKey::Param(index)) {
            return self
                .builder
                .build_load(self.ctx.ptr_type(AddressSpace::default()), slot, "param")
                .unwrap_or_ice(loc, "build_load failed");
        }
        self.get_param(index, loc)
    }

    fn get_param(&self, index: usize, loc: Loc) -> BasicValueEnum<'ctx> {
        let index = index
            .checked_add(self.param_offset)
            .unwrap_or_ice(loc, "param index overflow");
        self.current_fn
            .get_nth_param(
                u32::try_from(index).unwrap_or_ice(loc, "param index is larger than u32::MAX"),
            )
            .unwrap_or_ice_with(loc, || {
                format!(
                    "param index {index} out of range for arity {} of `{}`",
                    self.current_fn.count_params(),
                    self.current_fn.get_name().to_string_lossy()
                )
            })
    }

    fn codegen_let(
        &mut self,
        let_sym: SymbolId,
        let_value: &Located<MonoExpr>,
        in_body: &Located<MonoExpr>,
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let thunk = self.codegen_lazy_expr(let_value)?;
        let slot = self.bind_thunk(let_sym, thunk, loc);

        self.vars.insert(VarKey::Value(let_sym), slot);
        let result = self.codegen_expr(in_body);
        self.vars.remove(&VarKey::Value(let_sym));
        result
    }

    fn bind_thunk(
        &self,
        sym: SymbolId,
        thunk: BasicValueEnum<'ctx>,
        loc: Loc,
    ) -> PointerValue<'ctx> {
        let slot = self.build_entry_alloca(
            self.symbol_name(sym),
            self.ctx.ptr_type(AddressSpace::default()).into(),
            loc,
        );
        self.builder
            .build_store(slot, thunk)
            .unwrap_or_ice(loc, "build_store failed");
        slot
    }

    fn codegen_instance_thunk(
        &mut self,
        instance: &Instance,
        ty: &MonoType,
        loc: Loc,
    ) -> BasicValueEnum<'ctx> {
        if instance.args.is_empty() {
            // temporary caching bypass for `readln` until there is a proper purity solver
            if matches!(self.symbol_name(instance.sym), "readln" | "readfile") {
                let wrapper = self.instance_call_wrapper(instance, loc);
                let null = self.ctx.ptr_type(AddressSpace::default()).const_null();
                return self.make_thunk(wrapper, null, loc);
            }
            return self.nullary_instance_thunk(instance, loc).into();
        }
        let f = self.instance_function(instance, loc);
        let clo = self.function_as_closure(f, ty, loc);
        self.make_value_thunk(clo, ty, loc)
    }

    fn nullary_instance_thunk(&mut self, instance: &Instance, loc: Loc) -> PointerValue<'ctx> {
        let base = self.mangle(instance.sym, &instance.args, &instance.ret);
        let global_name = format!("{base}$thunk");
        if let Some(global) = self.module.get_global(&global_name) {
            return global.as_pointer_value();
        }

        let ptr_type = self.ctx.ptr_type(AddressSpace::default());
        let wrapper = self.instance_call_wrapper(instance, loc);

        let null = ptr_type.const_null();
        let init = self.ctx.const_struct(
            &[
                wrapper.as_global_value().as_pointer_value().into(),
                null.into(),
                self.ctx.i8_type().const_zero().into(),
                null.into(),
            ],
            false,
        );
        let global = self
            .module
            .add_global(self.thunk_st.into_struct_type(), None, &global_name);
        global.set_initializer(&init);
        global.set_constant(false);
        global.set_linkage(Linkage::Private);
        global.as_pointer_value()
    }

    fn instance_call_wrapper(&mut self, instance: &Instance, loc: Loc) -> FunctionValue<'ctx> {
        let base = self.mangle(instance.sym, &instance.args, &instance.ret);
        self.build_forcing_thunk(&format!("{base}$thunk$fn"), loc, |this, _| {
            let f = this.instance_function(instance, loc);
            this.builder
                .build_call(f, &[], "call")
                .unwrap_or_ice(loc, "build_call failed")
                .try_as_basic_value()
                .unwrap_basic()
                .into_pointer_value()
        })
    }

    fn instance_function(&self, inst: &Instance, loc: Loc) -> FunctionValue<'ctx> {
        let name = self.mangle(inst.sym, &inst.args, &inst.ret);
        self.get_runtime_function(&name, loc)
    }

    fn codegen_unary_op(
        &self,
        op: UnaryOp,
        val: BasicValueEnum<'ctx>,
        operand_type: &MonoType,
        loc: Loc,
    ) -> BasicValueEnum<'ctx> {
        match (op, operand_type) {
            (UnaryOp::Neg, MonoType::Int) => {
                let v = val.into_int_value();
                self.builder
                    .build_int_neg(v, "negtmp")
                    .unwrap_or_ice(loc, "build_int_neg failed")
                    .into()
            }
            (UnaryOp::Neg, MonoType::Float) => {
                let v = val.into_float_value();
                self.builder
                    .build_float_neg(v, "fnegtmp")
                    .unwrap_or_ice(loc, "build_float_neg failed")
                    .into()
            }
            (UnaryOp::Not, MonoType::Bool) => {
                let v = val.into_int_value();
                self.builder
                    .build_not(v, "nottmp")
                    .unwrap_or_ice(loc, "build_not failed")
                    .into()
            }
            (op, ty) => {
                unreachable!("unary op {op:?} on {ty:?} — should've been rejected by checker")
            }
        }
    }

    fn codegen_binary_op(
        &self,
        op: BinOp,
        lhs: BasicValueEnum<'ctx>,
        rhs: BasicValueEnum<'ctx>,
        operand_type: &MonoType,
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        if matches!(op, BinOp::Eq | BinOp::Ne) {
            let eq = self.codegen_eq(operand_type, lhs, rhs, loc)?;
            if matches!(op, BinOp::Ne) {
                return Ok(self
                    .builder
                    .build_not(eq.into_int_value(), "ne")
                    .unwrap_or_ice(loc, "build_not failed")
                    .into());
            }
            return Ok(eq);
        }

        Ok(match operand_type {
            MonoType::Int => {
                let l = lhs.into_int_value();
                let r = rhs.into_int_value();
                match op {
                    BinOp::Add => self
                        .builder
                        .build_int_add(l, r, "addtmp")
                        .unwrap_or_ice(loc, "build_int_add failed")
                        .into(),
                    BinOp::Sub => self
                        .builder
                        .build_int_sub(l, r, "subtmp")
                        .unwrap_or_ice(loc, "build_int_sub failed")
                        .into(),
                    BinOp::Mul => self
                        .builder
                        .build_int_mul(l, r, "multmp")
                        .unwrap_or_ice(loc, "build_int_mul failed")
                        .into(),
                    BinOp::Pow => {
                        let func = self
                            .module
                            .get_function("int_pow")
                            .unwrap_or_ice(loc, "runtime function `int_pow` isn't declared");
                        self.builder
                            .build_call(func, &[l.into(), r.into()], "powtmp")
                            .unwrap_or_ice(loc, "build_call failed")
                            .try_as_basic_value()
                            .unwrap_basic()
                    }
                    BinOp::Div => self
                        .builder
                        .build_int_signed_div(l, r, "divtmp")
                        .unwrap_or_ice(loc, "build_int_signed_div failed")
                        .into(),
                    BinOp::Mod => self
                        .builder
                        .build_int_signed_rem(l, r, "modtmp")
                        .unwrap_or_ice(loc, "build_int_signed_rem failed")
                        .into(),
                    BinOp::Eq => self
                        .builder
                        .build_int_compare(inkwell::IntPredicate::EQ, l, r, "eqtmp")
                        .unwrap_or_ice(loc, "build_int_compare failed")
                        .into(),
                    BinOp::Ne => self
                        .builder
                        .build_int_compare(inkwell::IntPredicate::NE, l, r, "netmp")
                        .unwrap_or_ice(loc, "build_int_compare failed")
                        .into(),
                    BinOp::Lt => self
                        .builder
                        .build_int_compare(inkwell::IntPredicate::SLT, l, r, "lttmp")
                        .unwrap_or_ice(loc, "build_int_compare failed")
                        .into(),
                    BinOp::Le => self
                        .builder
                        .build_int_compare(inkwell::IntPredicate::SLE, l, r, "letmp")
                        .unwrap_or_ice(loc, "build_int_compare failed")
                        .into(),
                    BinOp::Gt => self
                        .builder
                        .build_int_compare(inkwell::IntPredicate::SGT, l, r, "gttmp")
                        .unwrap_or_ice(loc, "build_int_compare failed")
                        .into(),
                    BinOp::Ge => self
                        .builder
                        .build_int_compare(inkwell::IntPredicate::SGE, l, r, "getmp")
                        .unwrap_or_ice(loc, "build_int_compare failed")
                        .into(),
                    BinOp::And => self
                        .builder
                        .build_and(l, r, "andtmp")
                        .unwrap_or_ice(loc, "build_and failed")
                        .into(),
                    BinOp::Or => self
                        .builder
                        .build_or(l, r, "ortmp")
                        .unwrap_or_ice(loc, "build_or failed")
                        .into(),
                    BinOp::Xor => self
                        .builder
                        .build_xor(l, r, "xortmp")
                        .unwrap_or_ice(loc, "build_xor failed")
                        .into(),
                }
            }
            MonoType::Float => {
                let l = lhs.into_float_value();
                let r = rhs.into_float_value();
                match op {
                    BinOp::Add => self
                        .builder
                        .build_float_add(l, r, "addtmp")
                        .unwrap_or_ice(loc, "build_float_add failed")
                        .into(),
                    BinOp::Sub => self
                        .builder
                        .build_float_sub(l, r, "subtmp")
                        .unwrap_or_ice(loc, "build_float_sub failed")
                        .into(),
                    BinOp::Mul => self
                        .builder
                        .build_float_mul(l, r, "multmp")
                        .unwrap_or_ice(loc, "build_float_mul failed")
                        .into(),
                    BinOp::Div => self
                        .builder
                        .build_float_div(l, r, "divtmp")
                        .unwrap_or_ice(loc, "build_float_div failed")
                        .into(),
                    BinOp::Eq => self
                        .builder
                        .build_float_compare(inkwell::FloatPredicate::OEQ, l, r, "eqtmp")
                        .unwrap_or_ice(loc, "build_float_compare failed")
                        .into(),
                    BinOp::Ne => self
                        .builder
                        .build_float_compare(inkwell::FloatPredicate::ONE, l, r, "netmp")
                        .unwrap_or_ice(loc, "build_float_compare failed")
                        .into(),
                    BinOp::Lt => self
                        .builder
                        .build_float_compare(inkwell::FloatPredicate::OLT, l, r, "lttmp")
                        .unwrap_or_ice(loc, "build_float_compare failed")
                        .into(),
                    BinOp::Le => self
                        .builder
                        .build_float_compare(inkwell::FloatPredicate::OLE, l, r, "letmp")
                        .unwrap_or_ice(loc, "build_float_compare failed")
                        .into(),
                    BinOp::Gt => self
                        .builder
                        .build_float_compare(inkwell::FloatPredicate::OGT, l, r, "gttmp")
                        .unwrap_or_ice(loc, "build_float_compare failed")
                        .into(),
                    BinOp::Ge => self
                        .builder
                        .build_float_compare(inkwell::FloatPredicate::OGE, l, r, "getmp")
                        .unwrap_or_ice(loc, "build_float_compare failed")
                        .into(),
                    _ => todo!("op {op:?} not valid on Float"),
                }
            }
            MonoType::Bool => {
                let l = lhs.into_int_value();
                let r = rhs.into_int_value();
                match op {
                    BinOp::And => self
                        .builder
                        .build_and(l, r, "andtmp")
                        .unwrap_or_ice(loc, "build_and failed")
                        .into(),
                    BinOp::Or => self
                        .builder
                        .build_or(l, r, "ortmp")
                        .unwrap_or_ice(loc, "build_or failed")
                        .into(),
                    BinOp::Xor => self
                        .builder
                        .build_xor(l, r, "xortmp")
                        .unwrap_or_ice(loc, "build_xor failed")
                        .into(),
                    BinOp::Eq => self
                        .builder
                        .build_int_compare(inkwell::IntPredicate::EQ, l, r, "eqtmp")
                        .unwrap_or_ice(loc, "build_int_compare failed")
                        .into(),
                    BinOp::Ne => self
                        .builder
                        .build_int_compare(inkwell::IntPredicate::NE, l, r, "netmp")
                        .unwrap_or_ice(loc, "build_int_compare failed")
                        .into(),
                    _ => todo!("op {op:?} not valid on Bool"),
                }
            }
            MonoType::Str => match op {
                BinOp::Add => {
                    let func = self.get_runtime_function("str_concat", loc);
                    let call = self
                        .builder
                        .build_call(func, &[lhs.into(), rhs.into()], "concat")
                        .unwrap_or_ice(loc, "build_call failed");
                    call.try_as_basic_value().unwrap_basic()
                }
                BinOp::Eq => {
                    let func = self.get_runtime_function("str_eq", loc);
                    let call = self
                        .builder
                        .build_call(func, &[lhs.into(), rhs.into()], "streq")
                        .unwrap_or_ice(loc, "build_call failed");
                    call.try_as_basic_value().unwrap_basic()
                }
                _ => {
                    todo!("string operator {:?} not implemented", op)
                }
            },
            MonoType::Named(..) => unimplemented!("bin op {op:?} on named type"),
            _ => unimplemented!("bin op on unimplemented type"),
        })
    }

    fn codegen_eq(
        &self,
        ty: &MonoType,
        lhs: BasicValueEnum<'ctx>,
        rhs: BasicValueEnum<'ctx>,
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        Ok(match ty {
            MonoType::Bool | MonoType::Int => self
                .builder
                .build_int_compare(
                    inkwell::IntPredicate::EQ,
                    lhs.into_int_value(),
                    rhs.into_int_value(),
                    "eq",
                )
                .unwrap_or_ice(loc, "build_int_compare failed")
                .into(),
            MonoType::Float => self
                .builder
                .build_float_compare(
                    inkwell::FloatPredicate::OEQ,
                    lhs.into_float_value(),
                    rhs.into_float_value(),
                    "eq",
                )
                .unwrap_or_ice(loc, "build_float_compare failed")
                .into(),
            MonoType::Str => self
                .builder
                .build_call(
                    self.get_runtime_function("str_eq", loc),
                    &[lhs.into(), rhs.into()],
                    "streq",
                )
                .unwrap_or_ice(loc, "build_call failed")
                .try_as_basic_value()
                .unwrap_basic(),
            MonoType::Unit => self.ctx.bool_type().const_int(1, false).into(),
            MonoType::Arrow { .. } => {
                self.codegen_closure_eq(lhs.into_struct_value(), rhs.into_struct_value(), loc)
            }
            MonoType::List { elements } => self.codegen_list_eq(
                elements,
                lhs.into_pointer_value(),
                rhs.into_pointer_value(),
                loc,
            )?,
            MonoType::Named(owner, type_args) => {
                let key = MonoType::Named(*owner, type_args.clone());
                let size = mono_type_size(&key);
                let recursive = self.eq_in_progress.borrow().iter().any(|seen| {
                    matches!(seen, MonoType::Named(seen_owner, _) if seen_owner == owner)
                        && mono_type_size(seen) <= size
                });
                if recursive {
                    return Err(error!(
                        ErrorKind::UnsupportedExpr,
                        loc,
                        format!(
                            "Cannot compare values of recursive type `{}`",
                            self.symbol_name(*owner)
                        )
                    ));
                }
                self.eq_in_progress.borrow_mut().insert(key.clone());
                let result = match self.type_defs.get(owner) {
                    Some(TypeDef::Enum { .. }) => Ok(self.codegen_enum_eq(
                        lhs.into_pointer_value(),
                        rhs.into_pointer_value(),
                        loc,
                    )),
                    Some(TypeDef::Struct { params, fields }) => {
                        let subst: HashMap<TypeVar, MonoType> = params
                            .iter()
                            .cloned()
                            .zip(type_args.iter().cloned())
                            .collect();
                        let fields: Vec<_> = fields
                            .iter()
                            .map(|(field, ty)| (*field, Self::mono_type_of(ty, &subst, loc)))
                            .collect();
                        self.codegen_struct_eq(
                            &fields,
                            lhs.into_pointer_value(),
                            rhs.into_pointer_value(),
                            loc,
                        )
                    }
                    None => ice!(loc, "type `{}` has no definition", self.symbol_name(*owner)),
                };
                self.eq_in_progress.borrow_mut().remove(&key);
                result?
            }
        })
    }

    fn codegen_enum_eq(
        &self,
        lhs: PointerValue<'ctx>,
        rhs: PointerValue<'ctx>,
        loc: Loc,
    ) -> BasicValueEnum<'ctx> {
        let i64_type = self.ctx.i64_type();
        let l = self
            .builder
            .build_load(i64_type, lhs, "lhs_tag")
            .unwrap_or_ice(loc, "build_load failed")
            .into_int_value();
        let r = self
            .builder
            .build_load(i64_type, rhs, "rhs_tag")
            .unwrap_or_ice(loc, "build_load failed")
            .into_int_value();
        self.builder
            .build_int_compare(inkwell::IntPredicate::EQ, l, r, "enum_eq")
            .unwrap_or_ice(loc, "build_int_compare failed")
            .into()
    }

    fn codegen_struct_eq(
        &self,
        fields: &[(SymbolId, MonoType)],
        lhs: PointerValue<'ctx>,
        rhs: PointerValue<'ctx>,
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let bool_type = self.ctx.bool_type();
        if fields.is_empty() {
            return Ok(bool_type.const_int(1, false).into());
        }

        let ptr_type = self.ctx.ptr_type(AddressSpace::default());
        let field_types = vec![ptr_type.into(); fields.len()];
        let struct_type = self.ctx.struct_type(&field_types, false);
        let result_slot = self.build_entry_alloca("struct_eq", bool_type.into(), loc);
        let end_bb = self
            .ctx
            .append_basic_block(self.current_fn, "struct_eq_end");

        for (index, (_, field_type)) in fields.iter().enumerate() {
            let idx = u32::try_from(index).unwrap_or_ice(loc, "struct has too many fields");
            let lslot = self
                .builder
                .build_struct_gep(struct_type, lhs, idx, "lhs_field")
                .unwrap_or_ice(loc, "build_struct_gep failed");
            let rslot = self
                .builder
                .build_struct_gep(struct_type, rhs, idx, "rhs_field")
                .unwrap_or_ice(loc, "build_struct_gep failed");
            let lthunk = self
                .builder
                .build_load(ptr_type, lslot, "lhs_thunk")
                .unwrap_or_ice(loc, "build_load failed");
            let rthunk = self
                .builder
                .build_load(ptr_type, rslot, "rhs_thunk")
                .unwrap_or_ice(loc, "build_load failed");
            let lvalue = self.force(lthunk, field_type, loc);
            let rvalue = self.force(rthunk, field_type, loc);
            let field_eq = self
                .codegen_eq(field_type, lvalue, rvalue, loc)?
                .into_int_value();

            self.builder
                .build_store(result_slot, field_eq)
                .unwrap_or_ice(loc, "build_store failed");
            let ok_bb = self.ctx.append_basic_block(self.current_fn, "struct_eq_ok");
            self.builder
                .build_conditional_branch(field_eq, ok_bb, end_bb)
                .unwrap_or_ice(loc, "build_conditional_branch failed");
            self.builder.position_at_end(ok_bb);
        }

        self.builder
            .build_unconditional_branch(end_bb)
            .unwrap_or_ice(loc, "build_unconditional_branch failed");
        self.builder.position_at_end(end_bb);
        Ok(self
            .builder
            .build_load(bool_type, result_slot, "struct_eq")
            .unwrap_or_ice(loc, "build_load failed"))
    }

    fn codegen_closure_eq(
        &self,
        lhs: StructValue<'ctx>,
        rhs: StructValue<'ctx>,
        loc: Loc,
    ) -> BasicValueEnum<'ctx> {
        let i64_type = self.ctx.i64_type();
        let mut eq = self.ctx.bool_type().const_int(1, false);
        for index in 0..2 {
            let l = self
                .builder
                .build_extract_value(lhs, index, "lhs_clo")
                .unwrap_or_ice(loc, "build_extract_value failed")
                .into_pointer_value();
            let r = self
                .builder
                .build_extract_value(rhs, index, "rhs_clo")
                .unwrap_or_ice(loc, "build_extract_value failed")
                .into_pointer_value();
            let l = self
                .builder
                .build_ptr_to_int(l, i64_type, "lhs_ptr")
                .unwrap_or_ice(loc, "build_ptr_to_int failed");
            let r = self
                .builder
                .build_ptr_to_int(r, i64_type, "rhs_ptr")
                .unwrap_or_ice(loc, "build_ptr_to_int failed");
            let part = self
                .builder
                .build_int_compare(inkwell::IntPredicate::EQ, l, r, "clo_eq")
                .unwrap_or_ice(loc, "build_int_compare failed");
            eq = self
                .builder
                .build_and(eq, part, "clo_eq")
                .unwrap_or_ice(loc, "build_and failed");
        }
        eq.into()
    }

    fn codegen_list_eq(
        &self,
        elements: &MonoType,
        lhs: PointerValue<'ctx>,
        rhs: PointerValue<'ctx>,
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let bool_type = self.ctx.bool_type();
        let ptr_type = self.ctx.ptr_type(AddressSpace::default());

        let l_slot = self.build_entry_alloca("eq_lhs", ptr_type.into(), loc);
        let r_slot = self.build_entry_alloca("eq_rhs", ptr_type.into(), loc);
        let result_slot = self.build_entry_alloca("eq_result", bool_type.into(), loc);
        self.builder
            .build_store(l_slot, lhs)
            .unwrap_or_ice(loc, "build_store failed");
        self.builder
            .build_store(r_slot, rhs)
            .unwrap_or_ice(loc, "build_store failed");

        let loop_bb = self.ctx.append_basic_block(self.current_fn, "list_eq_loop");
        let body_bb = self.ctx.append_basic_block(self.current_fn, "list_eq_body");
        let heads_bb = self
            .ctx
            .append_basic_block(self.current_fn, "list_eq_heads");
        let end_bb = self.ctx.append_basic_block(self.current_fn, "list_eq_end");
        self.builder
            .build_unconditional_branch(loop_bb)
            .unwrap_or_ice(loc, "build_unconditional_branch failed");

        self.builder.position_at_end(loop_bb);
        let l = self
            .builder
            .build_load(ptr_type, l_slot, "lhs")
            .unwrap_or_ice(loc, "build_load failed")
            .into_pointer_value();
        let r = self
            .builder
            .build_load(ptr_type, r_slot, "rhs")
            .unwrap_or_ice(loc, "build_load failed")
            .into_pointer_value();
        let l_nil = self
            .builder
            .build_is_null(l, "lhs_nil")
            .unwrap_or_ice(loc, "build_is_null failed");
        let r_nil = self
            .builder
            .build_is_null(r, "rhs_nil")
            .unwrap_or_ice(loc, "build_is_null failed");
        let both_nil = self
            .builder
            .build_and(l_nil, r_nil, "both_nil")
            .unwrap_or_ice(loc, "build_and failed");
        let either_nil = self
            .builder
            .build_or(l_nil, r_nil, "either_nil")
            .unwrap_or_ice(loc, "build_or failed");
        self.builder
            .build_store(result_slot, both_nil)
            .unwrap_or_ice(loc, "build_store failed");
        self.builder
            .build_conditional_branch(either_nil, end_bb, body_bb)
            .unwrap_or_ice(loc, "build_conditional_branch failed");

        self.builder.position_at_end(body_bb);
        let lhead = self.load_list_head(l, loc);
        let rhead = self.load_list_head(r, loc);
        let lvalue = self.force(lhead, elements, loc);
        let rvalue = self.force(rhead, elements, loc);
        let head_eq = self
            .codegen_eq(elements, lvalue, rvalue, loc)?
            .into_int_value();
        self.builder
            .build_conditional_branch(head_eq, heads_bb, end_bb)
            .unwrap_or_ice(loc, "build_conditional_branch failed");

        self.builder.position_at_end(heads_bb);
        let ltail = self.force_boxed(self.load_list_tail(l, loc).into_pointer_value(), loc);
        let rtail = self.force_boxed(self.load_list_tail(r, loc).into_pointer_value(), loc);
        self.builder
            .build_store(l_slot, ltail)
            .unwrap_or_ice(loc, "build_store failed");
        self.builder
            .build_store(r_slot, rtail)
            .unwrap_or_ice(loc, "build_store failed");
        self.builder
            .build_unconditional_branch(loop_bb)
            .unwrap_or_ice(loc, "build_unconditional_branch failed");

        self.builder.position_at_end(end_bb);
        Ok(self
            .builder
            .build_load(bool_type, result_slot, "list_eq")
            .unwrap_or_ice(loc, "build_load failed"))
    }

    fn mono_type_of(ty: &Type, subst: &HashMap<TypeVar, MonoType>, loc: Loc) -> MonoType {
        match ty {
            Type::Bool => MonoType::Bool,
            Type::Float => MonoType::Float,
            Type::Int => MonoType::Int,
            Type::Str => MonoType::Str,
            Type::Unit => MonoType::Unit,
            Type::Arrow { param, ret } => MonoType::Arrow {
                param: Box::new(Self::mono_type_of(param, subst, loc)),
                ret: Box::new(Self::mono_type_of(ret, subst, loc)),
            },
            Type::Action { ret } => Self::mono_type_of(ret, subst, loc),
            Type::List { elements } => MonoType::List {
                elements: Box::new(Self::mono_type_of(elements, subst, loc)),
            },
            Type::Named(sym, args) => MonoType::Named(
                *sym,
                args.iter()
                    .map(|arg| Self::mono_type_of(arg, subst, loc))
                    .collect(),
            ),
            Type::Var(var) => subst
                .get(var)
                .cloned()
                .unwrap_or_else(|| ice!(loc, "type variable left in a struct field type")),
        }
    }

    fn codegen_branches(
        &mut self,
        branches: &[(Located<MonoExpr>, Located<MonoExpr>)],
        otherwise: Option<&Located<MonoExpr>>,
        result_type: &MonoType,
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        match branches.split_first() {
            None => {
                if let Some(fallback) = otherwise {
                    self.codegen_expr(fallback)
                } else {
                    self.builder
                        .build_unreachable()
                        .unwrap_or_ice(loc, "build_unreachable failed");
                    Ok(self.llvm_type_of(result_type).const_zero())
                }
            }
            Some(((cond, body), rest)) => {
                let cond_val = self.codegen_expr(cond)?.into_int_value();

                let then_bb = self.ctx.append_basic_block(self.current_fn, "then");
                let else_bb = self.ctx.append_basic_block(self.current_fn, "else");
                let merge_bb = self.ctx.append_basic_block(self.current_fn, "ifcont");

                self.builder
                    .build_conditional_branch(cond_val, then_bb, else_bb)
                    .unwrap_or_ice(loc, "build_conditional_branch failed");

                self.builder.position_at_end(then_bb);
                let then_val = self.codegen_expr(body)?;
                let then_end_bb = self
                    .builder
                    .get_insert_block()
                    .unwrap_or_ice(loc, "builder lost its insertion point after codegen_expr");
                let then_terminated = then_end_bb.get_terminator().is_some();
                if !then_terminated {
                    self.builder
                        .build_unconditional_branch(merge_bb)
                        .unwrap_or_ice(loc, "build_unconditional_branch failed");
                }

                self.builder.position_at_end(else_bb);
                let else_val = self.codegen_branches(rest, otherwise, result_type, loc)?;
                let else_end_bb = self.builder.get_insert_block().unwrap_or_ice(
                    loc,
                    "builder lost its insertion point after codegen_branches",
                );
                let else_terminated = else_end_bb.get_terminator().is_some();
                if !else_terminated {
                    self.builder
                        .build_unconditional_branch(merge_bb)
                        .unwrap_or_ice(loc, "build_unconditional_branch failed");
                }

                self.builder.position_at_end(merge_bb);

                if then_terminated && else_terminated {
                    self.builder
                        .build_unreachable()
                        .unwrap_or_ice(loc, "build_unreachable failed");
                    return Ok(self.llvm_type_of(result_type).const_zero());
                }

                let phi = self
                    .builder
                    .build_phi(self.llvm_type_of(result_type), "ifresult")
                    .unwrap_or_ice(loc, "build_phi failed");

                if !then_terminated {
                    phi.add_incoming(&[(&then_val, then_end_bb)]);
                }
                if !else_terminated {
                    phi.add_incoming(&[(&else_val, else_end_bb)]);
                }

                Ok(phi.as_basic_value())
            }
        }
    }

    fn codegen_list_literal(
        &mut self,
        elements: &[Located<MonoExpr>],
        ty: &MonoType,
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let ptr_type = self.ctx.ptr_type(AddressSpace::default());
        if elements.is_empty() {
            return Ok(ptr_type.const_null().into());
        }

        let cons_alloc = self.get_runtime_function("cons_alloc", loc);
        let mut tail = self.make_value_thunk(ptr_type.const_null().into(), ty, loc);
        let mut list = ptr_type.const_null().into();
        for element in elements.iter().rev() {
            let head = self.codegen_lazy_expr(element)?;
            list = self
                .builder
                .build_call(cons_alloc, &[head.into(), tail.into()], "cons")
                .unwrap_or_ice(loc, "build_call failed")
                .try_as_basic_value()
                .unwrap_basic();
            tail = self.make_value_thunk(list, ty, loc);
        }

        Ok(list)
    }

    fn codegen_struct_literal(
        &mut self,
        fields: &[Located<MonoExpr>],
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let ptr_type = self.ctx.ptr_type(AddressSpace::default());
        let field_types = vec![ptr_type.into(); fields.len()];
        let struct_type = self.ctx.struct_type(&field_types, false);
        let size = struct_type
            .size_of()
            .unwrap_or_ice(loc, "struct type is unsized");
        let alloc = self.get_runtime_function("alloc_uninit", loc);
        let ptr = self
            .builder
            .build_call(alloc, &[size.into()], "struct")
            .unwrap_or_ice(loc, "build_call failed")
            .try_as_basic_value()
            .unwrap_basic()
            .into_pointer_value();

        for (index, field) in fields.iter().enumerate() {
            let thunk = self.codegen_lazy_expr(field)?;
            let idx = u32::try_from(index).unwrap_or_ice(loc, "struct has too many fields");
            let slot = self
                .builder
                .build_struct_gep(struct_type, ptr, idx, "field_slot")
                .unwrap_or_ice(loc, "build_struct_gep failed");
            self.builder
                .build_store(slot, thunk)
                .unwrap_or_ice(loc, "build_store failed");
        }

        Ok(ptr.into())
    }

    fn codegen_ctor(&self, tag: u32, loc: Loc) -> BasicValueEnum<'ctx> {
        let tag = self.ctx.i64_type().const_int(u64::from(tag), false);
        let box_fn = self.get_runtime_function("box_i64", loc);
        self.builder
            .build_call(box_fn, &[tag.into()], "ctor")
            .unwrap_or_ice(loc, "build_call failed")
            .try_as_basic_value()
            .unwrap_basic()
    }

    fn codegen_field(
        &mut self,
        object: &Located<MonoExpr>,
        index: usize,
        ty: &MonoType,
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let ptr_type = self.ctx.ptr_type(AddressSpace::default());
        let object = self.codegen_expr(object)?.into_pointer_value();
        let field_types = vec![ptr_type.into(); index + 1];
        let struct_type = self.ctx.struct_type(&field_types, false);
        let index = u32::try_from(index).unwrap_or_ice(loc, "field index is larger than u32::MAX");
        let slot = self
            .builder
            .build_struct_gep(struct_type, object, index, "field_slot")
            .unwrap_or_ice(loc, "build_struct_gep failed");
        let thunk = self
            .builder
            .build_load(ptr_type, slot, "field_thunk")
            .unwrap_or_ice(loc, "build_load failed");
        Ok(self.force(thunk, ty, loc))
    }

    fn codegen_is_tag(
        &mut self,
        expr: &Located<MonoExpr>,
        tag: u32,
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let value = self.codegen_expr(expr)?.into_pointer_value();
        let value = self
            .builder
            .build_load(self.ctx.i64_type(), value, "tag")
            .unwrap_or_ice(loc, "build_load failed")
            .into_int_value();
        let expected = self.ctx.i64_type().const_int(u64::from(tag), false);
        Ok(self
            .builder
            .build_int_compare(inkwell::IntPredicate::EQ, value, expected, "istag")
            .unwrap_or_ice(loc, "build_int_compare failed")
            .into())
    }

    fn codegen_cons_intrinsic(
        &mut self,
        head: &Located<MonoExpr>,
        tail: &Located<MonoExpr>,
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let head = self.codegen_lazy_expr(head)?;
        let tail = self.codegen_lazy_expr(tail)?;
        let cons_alloc = self.get_runtime_function("cons_alloc", loc);
        let call = self
            .builder
            .build_call(cons_alloc, &[head.into(), tail.into()], "cons")
            .unwrap_or_ice(loc, "build_call failed");
        Ok(call.try_as_basic_value().unwrap_basic())
    }

    fn codegen_print_intrinsic(
        &mut self,
        value: &Located<MonoExpr>,
        newline: bool,
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let val = self.codegen_expr(value)?;
        self.print_value(val, &value.node.ty, loc)?;

        if newline {
            self.call_runtime_discard("print_newline", &[], loc);
        }
        self.call_runtime_discard("print_flush", &[], loc);

        Ok(self.llvm_type_of(&MonoType::Unit).const_zero())
    }

    fn codegen_readln_intrinsic(&self, loc: Loc) -> BasicValueEnum<'ctx> {
        let readln = self.get_runtime_function("readln", loc);
        self.builder
            .build_call(readln, &[], "readln")
            .unwrap_or_ice(loc, "build_call failed")
            .try_as_basic_value()
            .unwrap_basic()
    }

    fn codegen_readfile_intrinsic(
        &mut self,
        path: &Located<MonoExpr>,
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let path = self.codegen_expr(path)?;
        let readfile = self.get_runtime_function("readfile", loc);
        Ok(self
            .builder
            .build_call(readfile, &[path.into()], "readfile")
            .unwrap_or_ice(loc, "build_call failed")
            .try_as_basic_value()
            .unwrap_basic())
    }

    fn codegen_sleep_intrinsic(
        &mut self,
        seconds: &Located<MonoExpr>,
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let seconds = self.codegen_expr(seconds)?;
        self.call_runtime_discard("sleep", &[seconds.into()], loc);
        Ok(self.llvm_type_of(&MonoType::Unit).const_zero())
    }

    fn codegen_exit_intrinsic(
        &mut self,
        code: &Located<MonoExpr>,
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let code = self.codegen_expr(code)?;
        self.call_runtime_discard("exit_process", &[code.into()], loc);
        Ok(self.llvm_type_of(&MonoType::Unit).const_zero())
    }

    fn codegen_len_intrinsic(
        &mut self,
        value: &Located<MonoExpr>,
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let ty = value.node.ty.clone();
        let value = self.codegen_expr(value)?;
        match ty {
            MonoType::Str => {
                let value = value.into_struct_value();
                Ok(self
                    .builder
                    .build_extract_value(value, 0, "strlen")
                    .unwrap_or_ice(loc, "build_extract_value failed"))
            }
            MonoType::List { .. } => {
                let func = self.get_runtime_function("list_len", loc);
                let call = self
                    .builder
                    .build_call(func, &[value.into()], "listlen")
                    .unwrap_or_ice(loc, "build_call failed");
                Ok(call.try_as_basic_value().unwrap_basic())
            }
            other => Err(error!(
                ErrorKind::UnsupportedExpr,
                loc,
                format!("`len` expects a Str or List, found {other}")
            )),
        }
    }

    fn codegen_slice_intrinsic(
        &mut self,
        value: &Located<MonoExpr>,
        start: &Located<MonoExpr>,
        end: &Located<MonoExpr>,
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let ty = value.node.ty.clone();
        let value = self.codegen_expr(value)?;
        let start = self.codegen_expr(start)?;
        let end = self.codegen_expr(end)?;
        let name = match ty {
            MonoType::Str => "str_slice",
            MonoType::List { .. } => "list_slice",
            other => {
                return Err(error!(
                    ErrorKind::UnsupportedExpr,
                    loc,
                    format!("`slice` expects a Str or List, found {other}")
                ));
            }
        };
        let func = self.get_runtime_function(name, loc);
        let call = self
            .builder
            .build_call(func, &[value.into(), start.into(), end.into()], "slice")
            .unwrap_or_ice(loc, "build_call failed");
        Ok(call.try_as_basic_value().unwrap_basic())
    }

    fn codegen_split_intrinsic(
        &mut self,
        value: &Located<MonoExpr>,
        delim: &Located<MonoExpr>,
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let value = self.codegen_expr(value)?;
        let delim = self.codegen_expr(delim)?;
        let func = self.get_runtime_function("str_split", loc);
        let call = self
            .builder
            .build_call(func, &[value.into(), delim.into()], "split")
            .unwrap_or_ice(loc, "build_call failed");
        Ok(call.try_as_basic_value().unwrap_basic())
    }

    fn codegen_str_to_int_intrinsic(
        &mut self,
        value: &Located<MonoExpr>,
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let value = self.codegen_expr(value)?;
        let func = self.get_runtime_function("str_to_int", loc);
        let call = self
            .builder
            .build_call(func, &[value.into()], "str_to_int")
            .unwrap_or_ice(loc, "build_call failed");
        Ok(call.try_as_basic_value().unwrap_basic())
    }

    fn codegen_int_to_str_intrinsic(
        &mut self,
        value: &Located<MonoExpr>,
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let value = self.codegen_expr(value)?;
        let func = self.get_runtime_function("int_to_str", loc);
        let call = self
            .builder
            .build_call(func, &[value.into()], "int_to_str")
            .unwrap_or_ice(loc, "build_call failed");
        Ok(call.try_as_basic_value().unwrap_basic())
    }

    fn print_value(&mut self, value: BasicValueEnum<'ctx>, ty: &MonoType, loc: Loc) -> Result<()> {
        match ty {
            MonoType::Bool => self.call_runtime_discard("print_bool", &[value.into()], loc),
            MonoType::Float => self.call_runtime_discard("print_f64", &[value.into()], loc),
            MonoType::Int => self.call_runtime_discard("print_i64", &[value.into()], loc),
            MonoType::Str => self.call_runtime_discard("print_str", &[value.into()], loc),
            MonoType::Unit => self.call_runtime_discard("print_unit", &[], loc),
            MonoType::Arrow { .. } => self.print_str_literal("<function>", loc)?,
            MonoType::Named(..) => {
                return Err(error!(
                    ErrorKind::UnsupportedExpr,
                    loc, "Printing structs and enums is not supported yet"
                ));
            }
            MonoType::List { elements } => {
                let printer = self.get_or_create_list_printer(ty, elements, loc)?;
                self.builder
                    .build_call(printer, &[value.into()], "print_list")
                    .unwrap_or_ice(loc, "build_call failed");
            }
        }
        Ok(())
    }

    /// Calls a runtime function for its side effect, discarding its result.
    fn call_runtime_discard(&self, name: &str, args: &[BasicMetadataValueEnum<'ctx>], loc: Loc) {
        let func = self.get_runtime_function(name, loc);
        self.builder
            .build_call(func, args, "call")
            .unwrap_or_ice(loc, "build_call failed");
    }

    fn print_str_literal(&self, s: &str, loc: Loc) -> Result<()> {
        let value = self.codegen_literal(&Lit::Str(s.to_owned()), loc)?;
        self.call_runtime_discard("print_str", &[value.into()], loc);
        Ok(())
    }

    fn get_or_create_list_printer(
        &mut self,
        list_type: &MonoType,
        element_type: &MonoType,
        loc: Loc,
    ) -> Result<FunctionValue<'ctx>> {
        if let Some(&printer) = self.list_printers.get(list_type) {
            return Ok(printer);
        }

        let ptr_type = self.ctx.ptr_type(AddressSpace::default());
        let bool_type = self.ctx.bool_type();
        let unit_type = self.ctx.struct_type(&[], false);
        let printer = self.module.add_function(
            &format!("$print<{list_type}>"),
            unit_type.fn_type(&[ptr_type.into()], false),
            None,
        );
        self.list_printers.insert(list_type.clone(), printer);

        let saved_vars = std::mem::take(&mut self.vars);
        let saved_fn = self.current_fn;
        let saved_block = self.builder.get_insert_block();

        self.current_fn = printer;
        let entry = self.ctx.append_basic_block(printer, "entry");
        self.builder.position_at_end(entry);

        let list = printer
            .get_nth_param(0)
            .unwrap_or_ice(loc, "list printer is missing its parameter");
        let current = self.build_entry_alloca("current", ptr_type.into(), loc);
        self.builder
            .build_store(current, list)
            .unwrap_or_ice(loc, "build_store failed");

        let first = self.build_entry_alloca("first", bool_type.into(), loc);
        self.builder
            .build_store(first, bool_type.const_int(1, false))
            .unwrap_or_ice(loc, "build_store failed");

        self.print_str_literal("[", loc)?;

        let cond_bb = self.ctx.append_basic_block(printer, "list_cond");
        let body_bb = self.ctx.append_basic_block(printer, "list_body");
        let separator_bb = self.ctx.append_basic_block(printer, "list_separator");
        let element_bb = self.ctx.append_basic_block(printer, "list_element");
        let done_bb = self.ctx.append_basic_block(printer, "list_done");

        self.builder
            .build_unconditional_branch(cond_bb)
            .unwrap_or_ice(loc, "build_unconditional_branch failed");

        self.builder.position_at_end(cond_bb);
        let head = self
            .builder
            .build_load(ptr_type, current, "current")
            .unwrap_or_ice(loc, "build_load failed");
        let is_empty = self
            .builder
            .build_is_null(head.into_pointer_value(), "is_empty")
            .unwrap_or_ice(loc, "build_is_null failed");
        self.builder
            .build_conditional_branch(is_empty, done_bb, body_bb)
            .unwrap_or_ice(loc, "build_conditional_branch failed");

        self.builder.position_at_end(body_bb);
        let is_first = self
            .builder
            .build_load(bool_type, first, "is_first")
            .unwrap_or_ice(loc, "build_load failed");
        self.builder
            .build_conditional_branch(is_first.into_int_value(), element_bb, separator_bb)
            .unwrap_or_ice(loc, "build_conditional_branch failed");

        self.builder.position_at_end(separator_bb);
        self.print_str_literal(", ", loc)?;
        self.builder
            .build_unconditional_branch(element_bb)
            .unwrap_or_ice(loc, "build_unconditional_branch failed");

        self.builder.position_at_end(element_bb);
        self.builder
            .build_store(first, bool_type.const_int(0, false))
            .unwrap_or_ice(loc, "build_store failed");

        let head = self
            .builder
            .build_load(ptr_type, current, "current")
            .unwrap_or_ice(loc, "build_load failed")
            .into_pointer_value();
        let head_field = self
            .builder
            .build_struct_gep(self.cons_st.into_struct_type(), head, 0, "head_field")
            .unwrap_or_ice(loc, "build_struct_gep failed");
        let head_thunk = self
            .builder
            .build_load(ptr_type, head_field, "head_thunk")
            .unwrap_or_ice(loc, "build_load failed");
        let value = self.force(head_thunk, element_type, loc);
        self.print_value(value, element_type, loc)?;

        let head = self
            .builder
            .build_load(ptr_type, current, "current")
            .unwrap_or_ice(loc, "build_load failed")
            .into_pointer_value();
        let tail_field = self
            .builder
            .build_struct_gep(self.cons_st.into_struct_type(), head, 1, "tail_field")
            .unwrap_or_ice(loc, "build_struct_gep failed");
        let tail_thunk = self
            .builder
            .build_load(ptr_type, tail_field, "tail_thunk")
            .unwrap_or_ice(loc, "build_load failed");
        let tail = self.force(tail_thunk, list_type, loc);
        self.builder
            .build_store(current, tail)
            .unwrap_or_ice(loc, "build_store failed");
        self.builder
            .build_unconditional_branch(cond_bb)
            .unwrap_or_ice(loc, "build_unconditional_branch failed");

        self.builder.position_at_end(done_bb);
        self.print_str_literal("]", loc)?;
        self.builder
            .build_return(Some(&unit_type.const_zero()))
            .unwrap_or_ice(loc, "build_return failed");

        self.vars = saved_vars;
        self.current_fn = saved_fn;
        if let Some(block) = saved_block {
            self.builder.position_at_end(block);
        }

        Ok(printer)
    }

    fn codegen_is_nil(
        &mut self,
        expr: &Located<MonoExpr>,
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let list_ptr = self.codegen_expr(expr)?.into_pointer_value();
        Ok(self
            .builder
            .build_is_null(list_ptr, "isnil")
            .unwrap_or_ice(loc, "build_is_null failed")
            .into())
    }

    fn load_list_head(&self, list: PointerValue<'ctx>, loc: Loc) -> BasicValueEnum<'ctx> {
        let head_field = self
            .builder
            .build_struct_gep(self.cons_st.into_struct_type(), list, 0, "head_field")
            .unwrap_or_ice(loc, "build_struct_gep failed");
        self.builder
            .build_load(
                self.ctx.ptr_type(AddressSpace::default()),
                head_field,
                "head_thunk",
            )
            .unwrap_or_ice(loc, "build_load failed")
    }

    fn load_list_tail(&self, list: PointerValue<'ctx>, loc: Loc) -> BasicValueEnum<'ctx> {
        let tail_field = self
            .builder
            .build_struct_gep(self.cons_st.into_struct_type(), list, 1, "tail_field")
            .unwrap_or_ice(loc, "build_struct_gep failed");
        self.builder
            .build_load(
                self.ctx.ptr_type(AddressSpace::default()),
                tail_field,
                "tail_thunk",
            )
            .unwrap_or_ice(loc, "build_load failed")
    }

    fn codegen_lambda(
        &mut self,
        pattern: &Located<Pat>,
        body: &Located<MonoExpr>,
        fn_type: &MonoType,
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let MonoType::Arrow { .. } = fn_type else {
            return Err(error!(
                ErrorKind::UnsupportedExpr,
                loc,
                format!("lambda type `{fn_type}` is not a function")
            ));
        };
        let mut bound = HashSet::new();
        pattern_symbols(pattern, &mut bound);

        let mut free = Vec::new();
        collect_free_vars(
            &body.node,
            &bound,
            &HashSet::new(),
            &mut free,
            &mut HashSet::new(),
        );

        let mut captured = Vec::with_capacity(free.len());
        for (key, ty) in &free {
            captured.push(self.load_thunk(*key, ty, loc));
        }
        let env = self.build_env(&captured, loc);
        let ptr_type = self.ctx.ptr_type(AddressSpace::default());
        let captured_types = vec![ptr_type.into(); captured.len()];

        let name = self.unique_name("lambda");
        let sig: Vec<BasicMetadataTypeEnum<'ctx>> = vec![ptr_type.into(), ptr_type.into()];
        let lifted = self
            .module
            .add_function(&name, ptr_type.fn_type(&sig, false), None);

        let saved_vars = std::mem::take(&mut self.vars);
        let saved_fn = self.current_fn;
        let saved_block = self.builder.get_insert_block();

        self.current_fn = lifted;
        self.builder
            .position_at_end(self.ctx.append_basic_block(lifted, "entry"));

        let env_arg = lifted
            .get_nth_param(0)
            .unwrap_or_ice(loc, "lambda has no environment parameter")
            .into_pointer_value();
        let loaded = self.load_env(env_arg, &captured_types, loc);
        for ((key, _), value) in free.iter().zip(loaded) {
            let slot = self.build_entry_alloca("captured", ptr_type.into(), loc);
            self.builder
                .build_store(slot, value)
                .unwrap_or_ice(loc, "build_store failed");
            self.vars.insert(*key, slot);
        }

        let arg = lifted
            .get_nth_param(1)
            .unwrap_or_ice(loc, "lambda has no parameter");
        self.bind_pattern(pattern, arg, loc)?;

        let ret_val = self.codegen_lazy_expr(body)?;
        self.build_return_if_unterminated(Some(&ret_val), loc);

        self.vars = saved_vars;
        self.current_fn = saved_fn;
        if let Some(bb) = saved_block {
            self.builder.position_at_end(bb);
        }

        let entry = self.build_lambda_entry(lifted, fn_type, loc);
        Ok(self.build_closure(entry.as_global_value().as_pointer_value(), env, loc))
    }

    fn bind_pattern(
        &mut self,
        pattern: &Located<Pat>,
        value: BasicValueEnum<'ctx>,
        loc: Loc,
    ) -> Result<()> {
        match &pattern.node {
            Pat::Any => Ok(()),
            Pat::Param(sym) => {
                let slot = self.build_entry_alloca(
                    self.symbol_name(*sym),
                    self.ctx.ptr_type(AddressSpace::default()).into(),
                    loc,
                );
                self.builder
                    .build_store(slot, value)
                    .unwrap_or_ice(loc, "build_store failed");
                self.vars.insert(VarKey::Value(*sym), slot);
                Ok(())
            }
            _ => Err(error!(
                ErrorKind::UnsupportedExpr,
                pattern.loc, "lambda patterns other than plain parameters are not supported yet"
            )),
        }
    }

    fn codegen_call_thunk(
        &mut self,
        callee: &Located<MonoExpr>,
        args: &[Located<MonoExpr>],
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let vals = args
            .iter()
            .map(|a| self.codegen_lazy_expr(a))
            .collect::<Result<Vec<_>>>()?;

        if let Some(f) = self.direct_function(&callee.node.kind, loc) {
            return Ok(self.call_direct_function(f, &callee.node.ty, &vals, loc));
        }
        let clo = self.codegen_expr(callee)?;
        Ok(self.apply_curried(clo, &callee.node.ty, &vals, loc))
    }

    fn direct_function(&self, kind: &MonoExprKind, loc: Loc) -> Option<FunctionValue<'ctx>> {
        match kind {
            MonoExprKind::Instance(instance) if !instance.args.is_empty() => {
                Some(self.instance_function(instance, loc))
            }
            MonoExprKind::Ident(sym) if !self.vars.contains_key(&VarKey::Value(*sym)) => Some({
                (&self)
                    .module
                    .get_function((&self).symbol_name(*sym))
                    .unwrap_or_ice_with(loc, || {
                        format!("could not find `{}`", (&self).symbol_name(*sym))
                    })
            }),
            _ => None,
        }
    }

    fn call_direct_function(
        &mut self,
        f: FunctionValue<'ctx>,
        fn_type: &MonoType,
        args: &[BasicValueEnum<'ctx>],
        loc: Loc,
    ) -> BasicValueEnum<'ctx> {
        let arity = f.count_params() as usize;
        if args.len() < arity {
            let clo = self.function_as_closure(f, fn_type, loc);
            return self.apply_curried(clo, fn_type, args, loc);
        }

        let meta: Vec<_> = args[..arity].iter().map(|&v| v.into()).collect();
        let result = self
            .builder
            .build_call(f, &meta, "call")
            .unwrap_or_ice(loc, "build_call failed")
            .try_as_basic_value()
            .unwrap_basic();

        if args.len() == arity {
            result
        } else {
            let rest_type = ret_after(fn_type, arity);
            let clo = self.force(result, rest_type, loc);
            self.apply_curried(clo, rest_type, &args[arity..], loc)
        }
    }

    fn apply_curried(
        &mut self,
        clo: BasicValueEnum<'ctx>,
        fn_type: &MonoType,
        args: &[BasicValueEnum<'ctx>],
        loc: Loc,
    ) -> BasicValueEnum<'ctx> {
        let (params, ret) = arrow_parts(fn_type);
        if args.len() < params.len() {
            let clo = self.partial_apply(clo, fn_type, args, loc);
            return self.make_value_thunk(clo, fn_type, loc);
        }

        let result = self.call_closure(clo, &args[..params.len()], loc);
        if args.len() == params.len() {
            result
        } else {
            let clo = self.force(result, ret, loc);
            self.apply_curried(clo, ret, &args[params.len()..], loc)
        }
    }

    fn partial_apply(
        &mut self,
        clo: BasicValueEnum<'ctx>,
        fn_type: &MonoType,
        applied: &[BasicValueEnum<'ctx>],
        loc: Loc,
    ) -> BasicValueEnum<'ctx> {
        let (params, _) = arrow_parts(fn_type);
        let remaining = &params[applied.len()..];

        let mut captured = Vec::with_capacity(applied.len() + 1);
        captured.push(clo);
        captured.extend_from_slice(applied);
        let captured_types: Vec<_> = captured.iter().map(BasicValueEnum::get_type).collect();
        let env = self.build_env(&captured, loc);

        let name = self.unique_name("partial");
        let entry = self.build_closure_entry(&name, remaining, loc, |this, env, args| {
            let loaded = this.load_env(env, &captured_types, loc);
            let old_clo = loaded[0].into_struct_value();
            let fn_ptr = this
                .builder
                .build_extract_value(old_clo, 0, "fn")
                .unwrap_or_ice(loc, "build_extract_value failed")
                .into_pointer_value();
            let old_env = this
                .builder
                .build_extract_value(old_clo, 1, "env")
                .unwrap_or_ice(loc, "build_extract_value failed");

            let ptr_type = this.ctx.ptr_type(AddressSpace::default());
            let underlying_types: Vec<BasicMetadataTypeEnum<'ctx>> =
                vec![ptr_type.into(); captured.len() + remaining.len()];
            let underlying_type = ptr_type.fn_type(&underlying_types, false);

            let mut call_args: Vec<BasicMetadataValueEnum<'ctx>> = vec![old_env.into()];
            call_args.extend(loaded[1..].iter().map(|&v| BasicMetadataValueEnum::from(v)));
            call_args.extend(args.iter().map(|&v| BasicMetadataValueEnum::from(v)));
            this.builder
                .build_indirect_call(underlying_type, fn_ptr, &call_args, "partial")
                .unwrap_or_ice(loc, "build_indirect_call failed")
                .try_as_basic_value()
                .unwrap_basic()
        });

        self.build_closure(entry.as_global_value().as_pointer_value(), env, loc)
    }

    fn call_closure(
        &self,
        clo: BasicValueEnum<'ctx>,
        args: &[BasicValueEnum<'ctx>],
        loc: Loc,
    ) -> BasicValueEnum<'ctx> {
        let clo = clo.into_struct_value();
        let fn_ptr = self
            .builder
            .build_extract_value(clo, 0, "fn")
            .unwrap_or_ice(loc, "build_extract_value failed")
            .into_pointer_value();
        let env = self
            .builder
            .build_extract_value(clo, 1, "env")
            .unwrap_or_ice(loc, "build_extract_value failed");

        let ptr_type = self.ctx.ptr_type(AddressSpace::default());
        let mut types: Vec<BasicMetadataTypeEnum<'ctx>> = vec![ptr_type.into()];
        types.extend(args.iter().map(|_| BasicMetadataTypeEnum::from(ptr_type)));
        let fn_type = ptr_type.fn_type(&types, false);

        let mut call_args = vec![env.into()];
        call_args.extend(args.iter().map(|&a| BasicMetadataValueEnum::from(a)));
        self.builder
            .build_indirect_call(fn_type, fn_ptr, &call_args, "apply")
            .unwrap_or_ice(loc, "build_indirect_call failed")
            .try_as_basic_value()
            .unwrap_basic()
    }

    fn function_as_closure(
        &mut self,
        f: FunctionValue<'ctx>,
        fn_type: &MonoType,
        loc: Loc,
    ) -> BasicValueEnum<'ctx> {
        let entry = self.direct_fn_entry(f, fn_type, loc);
        let no_env = self.ctx.ptr_type(AddressSpace::default()).const_null();
        self.build_closure(entry.as_global_value().as_pointer_value(), no_env, loc)
    }

    fn direct_fn_entry(
        &mut self,
        f: FunctionValue<'ctx>,
        fn_type: &MonoType,
        loc: Loc,
    ) -> FunctionValue<'ctx> {
        let name = format!("{}$clo", f.get_name().to_string_lossy());
        let (params, _) = arrow_parts(fn_type);
        if let Some(t) = self.module.get_function(&name) {
            debug_assert_eq!(
                t.count_params() as usize,
                params.len() + 1,
                "cached curried function entry `{name}` has the wrong arity"
            );
            return t;
        }

        let arity = f.count_params() as usize;
        assert!(
            arity <= params.len(),
            "function `{}` has more parameters than its type `{fn_type}`",
            f.get_name().to_string_lossy()
        );

        self.build_closure_entry(&name, &params, loc, |this, _env, args| {
            let meta: Vec<_> = args[..arity].iter().map(|&v| v.into()).collect();
            let result = this
                .builder
                .build_call(f, &meta, "fwd")
                .unwrap_or_ice(loc, "build_call failed")
                .try_as_basic_value()
                .unwrap_basic();

            // overapply the rest of the arguments to the returned function
            if params.len() > arity {
                let rest_type = ret_after(fn_type, arity);
                let clo = this.force(result, rest_type, loc);
                this.apply_curried(clo, rest_type, &args[arity..], loc)
            } else {
                result
            }
        })
    }

    fn build_lambda_entry(
        &mut self,
        f: FunctionValue<'ctx>,
        fn_type: &MonoType,
        loc: Loc,
    ) -> FunctionValue<'ctx> {
        let name = format!("{}$clo", f.get_name().to_string_lossy());
        let (params, _) = arrow_parts(fn_type);
        if let Some(t) = self.module.get_function(&name) {
            debug_assert_eq!(
                t.count_params() as usize,
                params.len() + 1,
                "cached curried lambda entry `{name}` has the wrong arity"
            );
            return t;
        }

        self.build_closure_entry(&name, &params, loc, |this, env, args| {
            let first = args
                .first()
                .copied()
                .unwrap_or_ice(loc, "curried lambda entry has no parameter");
            let result = this
                .builder
                .build_call(f, &[env.into(), first.into()], "fwd")
                .unwrap_or_ice(loc, "build_call failed")
                .try_as_basic_value()
                .unwrap_basic();

            if params.len() > 1 {
                let rest_type = ret_after(fn_type, 1);
                let clo = this.force(result, rest_type, loc);
                this.apply_curried(clo, rest_type, &args[1..], loc)
            } else {
                result
            }
        })
    }

    fn build_closure(
        &self,
        f: PointerValue<'ctx>,
        env: PointerValue<'ctx>,
        loc: Loc,
    ) -> BasicValueEnum<'ctx> {
        let undef = self.clo_st.into_struct_type().get_undef();
        let with_fn = self
            .builder
            .build_insert_value(undef, f, 0, "clo_fn")
            .unwrap_or_ice(loc, "build_insert_value failed");
        self.builder
            .build_insert_value(with_fn, env, 1, "clo")
            .unwrap_or_ice(loc, "build_insert_value failed")
            .into_struct_value()
            .into()
    }

    /// A closure entry is a wrapper of the form `(env, params...) -> ret`.
    /// It takes all parameters of the original function;
    /// for a partially applied function, it takes all remaining parameters.
    fn build_closure_entry(
        &mut self,
        name: &str,
        params: &[&MonoType],
        loc: Loc,
        emit_body: impl FnOnce(
            &mut Self,
            PointerValue<'ctx>,
            &[BasicValueEnum<'ctx>],
        ) -> BasicValueEnum<'ctx>,
    ) -> FunctionValue<'ctx> {
        let ptr_type = self.ctx.ptr_type(AddressSpace::default());
        let mut types: Vec<BasicMetadataTypeEnum<'ctx>> = vec![ptr_type.into()];
        types.extend(params.iter().map(|_| BasicMetadataTypeEnum::from(ptr_type)));
        let entry = self
            .module
            .add_function(name, ptr_type.fn_type(&types, false), None);

        let saved = self.builder.get_insert_block();
        self.builder
            .position_at_end(self.ctx.append_basic_block(entry, "entry"));
        let env = entry
            .get_nth_param(0)
            .unwrap_or_ice(loc, "closure entry has no environment parameter")
            .into_pointer_value();
        let args: Vec<BasicValueEnum<'ctx>> = entry.get_param_iter().skip(1).collect();

        let result = emit_body(self, env, &args);
        self.builder
            .build_return(Some(&result))
            .unwrap_or_ice(loc, "build_return failed");

        if let Some(bb) = saved {
            self.builder.position_at_end(bb);
        }
        entry
    }

    fn build_env(&self, vals: &[BasicValueEnum<'ctx>], loc: Loc) -> PointerValue<'ctx> {
        if vals.is_empty() {
            return self.ctx.ptr_type(AddressSpace::default()).const_null();
        }
        let types: Vec<_> = vals.iter().map(BasicValueEnum::get_type).collect();
        let env_type = self.ctx.struct_type(&types, false);
        let alloc_uninit = self.get_runtime_function("alloc_uninit", loc);
        let size = env_type.size_of().unwrap_or_ice(loc, "env type is unsized");
        let env = self
            .builder
            .build_call(alloc_uninit, &[size.into()], "env")
            .unwrap_or_ice(loc, "build_call failed")
            .try_as_basic_value()
            .unwrap_basic()
            .into_pointer_value();
        for (i, v) in vals.iter().enumerate() {
            let idx = u32::try_from(i).unwrap_or_ice(loc, "env too large");
            let slot = self
                .builder
                .build_struct_gep(env_type, env, idx, "env_slot")
                .unwrap_or_ice(loc, "build_struct_gep failed");
            self.builder
                .build_store(slot, *v)
                .unwrap_or_ice(loc, "build_store failed");
        }
        env
    }

    fn load_env(
        &self,
        env: PointerValue<'ctx>,
        types: &[BasicTypeEnum<'ctx>],
        loc: Loc,
    ) -> Vec<BasicValueEnum<'ctx>> {
        let env_type = self.ctx.struct_type(types, false);
        types
            .iter()
            .enumerate()
            .map(|(i, ty)| {
                let idx = u32::try_from(i).unwrap_or_ice(loc, "env too large");
                let slot = self
                    .builder
                    .build_struct_gep(env_type, env, idx, "env_slot")
                    .unwrap_or_ice(loc, "build_struct_gep failed");
                self.builder
                    .build_load(*ty, slot, "saved")
                    .unwrap_or_ice(loc, "build_load failed")
            })
            .collect()
    }

    fn llvm_type_of(&self, ty: &MonoType) -> BasicTypeEnum<'ctx> {
        match ty {
            MonoType::Bool => self.ctx.bool_type().into(),
            MonoType::Float => self.ctx.f64_type().into(),
            MonoType::Int => self.ctx.i64_type().into(),
            MonoType::Str => self.str_st,
            MonoType::Unit => self.ctx.struct_type(&[], false).into(),
            MonoType::List { .. } => self.ctx.ptr_type(AddressSpace::default()).into(),
            MonoType::Named(..) => self.ctx.ptr_type(AddressSpace::default()).into(),
            MonoType::Arrow { .. } => self.clo_st,
        }
    }

    fn box_to_ptr(
        &self,
        val: BasicValueEnum<'ctx>,
        ty: &MonoType,
        loc: Loc,
    ) -> BasicValueEnum<'ctx> {
        let fn_name = match ty {
            MonoType::Bool => "box_bool",
            MonoType::Int => "box_i64",
            MonoType::Float => "box_f64",
            MonoType::Str => "box_str",
            MonoType::Arrow { .. } => "box_closure",
            // boxing a unit does nothing
            MonoType::Unit => {
                return self
                    .ctx
                    .ptr_type(AddressSpace::default())
                    .const_null()
                    .into();
            }
            MonoType::List { .. } | MonoType::Named(..) => return val,
        };

        self.builder
            .build_call(
                self.get_runtime_function(fn_name, loc),
                &[val.into()],
                "boxed",
            )
            .unwrap_or_ice(loc, "build_call failed")
            .try_as_basic_value()
            .unwrap_basic()
    }

    fn unbox_from_ptr(
        &self,
        boxed_ptr: PointerValue<'ctx>,
        ty: &MonoType,
        loc: Loc,
    ) -> BasicValueEnum<'ctx> {
        // these types must stay boxed
        if matches!(ty, MonoType::List { .. } | MonoType::Named(..)) {
            return boxed_ptr.into();
        }
        // unit has no representation to load
        if matches!(ty, MonoType::Unit) {
            return self.llvm_type_of(ty).const_zero();
        }

        self.builder
            .build_load(self.llvm_type_of(ty), boxed_ptr, "unboxed")
            .unwrap_or_ice(loc, "build_load failed")
    }

    fn get_runtime_function(&self, name: &str, loc: Loc) -> FunctionValue<'ctx> {
        self.module.get_function(name).unwrap_or_ice_with(loc, || {
            format!("runtime function `{name}` was never declared")
        })
    }

    fn declare_runtime_functions(&self) {
        let i64_type = self.ctx.i64_type();
        let ptr_type = self.ctx.ptr_type(AddressSpace::default());
        let unit_type = self.ctx.struct_type(&[], false);

        self.module
            .add_function("gc_init", self.ctx.void_type().fn_type(&[], false), None);
        self.module.add_function(
            "str_concat",
            self.str_st
                .fn_type(&[self.str_st.into(), self.str_st.into()], false),
            None,
        );
        self.module.add_function(
            "str_eq",
            self.ctx
                .bool_type()
                .fn_type(&[self.str_st.into(), self.str_st.into()], false),
            None,
        );
        self.module.add_function(
            "str_slice",
            self.str_st.fn_type(
                &[self.str_st.into(), i64_type.into(), i64_type.into()],
                false,
            ),
            None,
        );
        self.module.add_function(
            "str_split",
            ptr_type.fn_type(&[self.str_st.into(), self.str_st.into()], false),
            None,
        );
        self.module.add_function(
            "str_to_int",
            i64_type.fn_type(&[self.str_st.into()], false),
            None,
        );
        self.module.add_function(
            "int_to_str",
            self.str_st.fn_type(&[i64_type.into()], false),
            None,
        );
        self.module.add_function(
            "print_str",
            unit_type.fn_type(&[self.str_st.into()], false),
            None,
        );
        self.module.add_function(
            "print_i64",
            unit_type.fn_type(&[i64_type.into()], false),
            None,
        );
        self.module.add_function(
            "print_f64",
            unit_type.fn_type(&[self.ctx.f64_type().into()], false),
            None,
        );
        self.module.add_function(
            "print_bool",
            unit_type.fn_type(&[self.ctx.bool_type().into()], false),
            None,
        );
        self.module
            .add_function("print_unit", unit_type.fn_type(&[], false), None);
        self.module
            .add_function("print_newline", unit_type.fn_type(&[], false), None);
        self.module
            .add_function("print_flush", unit_type.fn_type(&[], false), None);
        self.module
            .add_function("readln", self.str_st.fn_type(&[], false), None);
        self.module.add_function(
            "readfile",
            self.str_st.fn_type(&[self.str_st.into()], false),
            None,
        );
        self.module
            .add_function("sleep", unit_type.fn_type(&[i64_type.into()], false), None);
        self.module.add_function(
            "exit_process",
            unit_type.fn_type(&[i64_type.into()], false),
            None,
        );
        self.module.add_function(
            "cons_alloc",
            ptr_type.fn_type(&[ptr_type.into(), ptr_type.into()], false),
            None,
        );
        self.module.add_function(
            "list_len",
            i64_type.fn_type(&[ptr_type.into()], false),
            None,
        );
        self.module.add_function(
            "list_slice",
            ptr_type.fn_type(&[ptr_type.into(), i64_type.into(), i64_type.into()], false),
            None,
        );
        self.module.add_function(
            "alloc_uninit",
            ptr_type.fn_type(&[i64_type.into()], false),
            None,
        );
        self.module.add_function(
            "box_bool",
            ptr_type.fn_type(&[self.ctx.bool_type().into()], false),
            None,
        );
        self.module.add_function(
            "box_f64",
            ptr_type.fn_type(&[self.ctx.f64_type().into()], false),
            None,
        );
        self.module
            .add_function("box_i64", ptr_type.fn_type(&[i64_type.into()], false), None);
        self.module.add_function(
            "thunk_new",
            ptr_type.fn_type(&[ptr_type.into(), ptr_type.into()], false),
            None,
        );
        self.module.add_function(
            "thunk_value",
            ptr_type.fn_type(&[ptr_type.into()], false),
            None,
        );
        self.module.add_function(
            "thunk_force",
            ptr_type.fn_type(&[ptr_type.into()], false),
            None,
        );

        self.module.add_function(
            "box_str",
            ptr_type.fn_type(&[self.str_st.into()], false),
            None,
        );
        self.module.add_function(
            "box_closure",
            ptr_type.fn_type(&[self.clo_st.into()], false),
            None,
        );
        self.module.add_function(
            "int_pow",
            self.ctx
                .i64_type()
                .fn_type(&[i64_type.into(), i64_type.into()], false),
            None,
        );
    }

    fn build_entry_alloca(
        &self,
        name: &str,
        ty: BasicTypeEnum<'ctx>,
        loc: Loc,
    ) -> PointerValue<'ctx> {
        let entry = self
            .current_fn
            .get_first_basic_block()
            .unwrap_or_ice(loc, "function must have an entry block");

        let tmp_builder = self.ctx.create_builder();
        match entry.get_first_instruction() {
            Some(first) => tmp_builder.position_before(&first),
            None => tmp_builder.position_at_end(entry),
        }

        tmp_builder
            .build_alloca(ty, name)
            .unwrap_or_ice(loc, "build_alloca failed")
    }

    fn build_return_if_unterminated(&self, ret_val: Option<&dyn BasicValue<'ctx>>, loc: Loc) {
        let terminated = self
            .builder
            .get_insert_block()
            .is_some_and(|bb| bb.get_terminator().is_some());
        if !terminated {
            self.builder
                .build_return(ret_val)
                .unwrap_or_ice(loc, "build_return failed");
        }
    }

    fn mangle(&self, sym: SymbolId, args: &[MonoType], ret: &MonoType) -> String {
        let mut s = format!("{}#{}", self.symbol_name(sym), sym.index());
        let args: Vec<_> = args.iter().map(ToString::to_string).collect();
        s.push('<');
        s.push_str(&args.join(","));
        s.push_str(">^");
        s.push_str(&ret.to_string());
        s
    }

    fn symbol_name(&self, sym: SymbolId) -> &str {
        &self.symbols[sym].node
    }

    fn unique_name(&mut self, prefix: &str) -> String {
        let n = self.entry_counter;
        self.entry_counter += 1;
        format!("${prefix}{n}")
    }

    fn into_module(self) -> Module<'ctx> {
        self.build_return_if_unterminated(
            Some(&self.ctx.i32_type().const_int(0, false)),
            Loc::zero(),
        );
        self.module
    }
}

fn param_bound(arity: usize) -> HashSet<VarKey> {
    (0..arity).map(VarKey::Param).collect()
}

fn arrow_type(sig: &ConcreteSignature) -> MonoType {
    sig.params
        .iter()
        .rev()
        .fold(sig.ret.clone(), |ret, param| MonoType::Arrow {
            param: Box::new(param.clone()),
            ret: Box::new(ret),
        })
}

/// Splits a curried function type into its parameter types and final returned value.
fn arrow_parts(ty: &MonoType) -> (Vec<&MonoType>, &MonoType) {
    let mut params = Vec::new();
    let mut cur = ty;
    while let MonoType::Arrow { param, ret } = cur {
        params.push(param.as_ref());
        cur = ret.as_ref();
    }
    (params, cur)
}

fn collect_free_vars(
    expr: &MonoExpr,
    bound: &HashSet<VarKey>,
    inner: &HashSet<u32>,
    out: &mut Vec<(VarKey, MonoType)>,
    seen: &mut HashSet<VarKey>,
) {
    match &expr.kind {
        MonoExprKind::Ident(sym) => {
            let key = VarKey::Value(*sym);
            if !bound.contains(&key) && seen.insert(key) {
                out.push((key, expr.ty.clone()));
            }
        }
        MonoExprKind::LocalRef(key) => {
            let var = VarKey::Local(*key);
            if !inner.contains(&key.scope_instance) && !bound.contains(&var) && seen.insert(var) {
                out.push((var, expr.ty.clone()));
            }
        }
        MonoExprKind::Param(index) => {
            let key = VarKey::Param(*index);
            if !bound.contains(&key) && seen.insert(key) {
                out.push((key, expr.ty.clone()));
            }
        }
        MonoExprKind::Lit(_)
        | MonoExprKind::Instance(_)
        | MonoExprKind::Ctor { .. }
        | MonoExprKind::Readln => {}
        MonoExprKind::Readfile(path) => {
            collect_free_vars(&path.node, bound, inner, out, seen);
        }
        MonoExprKind::Unary { expr, .. }
        | MonoExprKind::IsNil(expr)
        | MonoExprKind::Head(expr)
        | MonoExprKind::Tail(expr)
        | MonoExprKind::Field { object: expr, .. }
        | MonoExprKind::IsTag { expr, .. }
        | MonoExprKind::Len(expr)
        | MonoExprKind::Exit(expr)
        | MonoExprKind::StrToInt(expr)
        | MonoExprKind::IntToStr(expr) => {
            collect_free_vars(&expr.node, bound, inner, out, seen);
        }
        MonoExprKind::Split { value, delim } => {
            collect_free_vars(&value.node, bound, inner, out, seen);
            collect_free_vars(&delim.node, bound, inner, out, seen);
        }
        MonoExprKind::Binary { left, right, .. } => {
            collect_free_vars(&left.node, bound, inner, out, seen);
            collect_free_vars(&right.node, bound, inner, out, seen);
        }
        MonoExprKind::Call { function, args } => {
            collect_free_vars(&function.node, bound, inner, out, seen);
            for arg in args {
                collect_free_vars(&arg.node, bound, inner, out, seen);
            }
        }
        MonoExprKind::LetIn {
            let_sym,
            let_value,
            in_body,
        } => {
            collect_free_vars(&let_value.node, bound, inner, out, seen);
            let mut inner_bound = bound.clone();
            inner_bound.insert(VarKey::Value(*let_sym));
            collect_free_vars(&in_body.node, &inner_bound, inner, out, seen);
        }
        MonoExprKind::If {
            branches,
            otherwise,
        } => {
            for (cond, body) in branches {
                collect_free_vars(&cond.node, bound, inner, out, seen);
                collect_free_vars(&body.node, bound, inner, out, seen);
            }
            collect_free_vars(&otherwise.node, bound, inner, out, seen);
        }
        MonoExprKind::ExhaustiveMatch { branches } => {
            for (cond, body) in branches {
                collect_free_vars(&cond.node, bound, inner, out, seen);
                collect_free_vars(&body.node, bound, inner, out, seen);
            }
        }
        MonoExprKind::Lambda { pattern, body } => {
            let mut inner_bound = bound.clone();
            pattern_symbols(pattern, &mut inner_bound);
            collect_free_vars(&body.node, &inner_bound, inner, out, seen);
        }
        MonoExprKind::List { elements } => {
            for element in elements {
                collect_free_vars(&element.node, bound, inner, out, seen);
            }
        }
        MonoExprKind::StructLit { fields } => {
            for field in fields {
                collect_free_vars(&field.node, bound, inner, out, seen);
            }
        }
        MonoExprKind::Block { stmts, result } => {
            collect_block_free_vars(stmts, result, bound, inner, out, seen);
        }
        MonoExprKind::Cons { head, tail } => {
            collect_free_vars(&head.node, bound, inner, out, seen);
            collect_free_vars(&tail.node, bound, inner, out, seen);
        }
        MonoExprKind::Print { value, .. } => {
            collect_free_vars(&value.node, bound, inner, out, seen);
        }
        MonoExprKind::Sleep { seconds } => {
            collect_free_vars(&seconds.node, bound, inner, out, seen);
        }
        MonoExprKind::Slice { value, start, end } => {
            collect_free_vars(&value.node, bound, inner, out, seen);
            collect_free_vars(&start.node, bound, inner, out, seen);
            collect_free_vars(&end.node, bound, inner, out, seen);
        }
    }
}

fn collect_block_free_vars(
    stmts: &[Located<MonoStmt>],
    result: &Located<MonoExpr>,
    bound: &HashSet<VarKey>,
    inner: &HashSet<u32>,
    out: &mut Vec<(VarKey, MonoType)>,
    seen: &mut HashSet<VarKey>,
) {
    let defs = local_scope_instances(stmts);
    let mut nested_inner = inner.clone();
    nested_inner.extend(defs.iter().copied());

    for stmt in stmts {
        collect_stmt_free_vars(stmt, bound, &nested_inner, out, seen);
    }
    collect_free_vars(&result.node, bound, &nested_inner, out, seen);
}

fn local_scope_instances(stmts: &[Located<MonoStmt>]) -> HashSet<u32> {
    stmts
        .iter()
        .filter_map(|stmt| match &stmt.node {
            MonoStmt::LocalFunction(f) => Some(f.scope_instance),
            _ => None,
        })
        .collect()
}

fn collect_stmt_free_vars(
    stmt: &Located<MonoStmt>,
    bound: &HashSet<VarKey>,
    inner: &HashSet<u32>,
    out: &mut Vec<(VarKey, MonoType)>,
    seen: &mut HashSet<VarKey>,
) {
    match &stmt.node {
        MonoStmt::Expr(expr) => {
            collect_free_vars(expr, bound, inner, out, seen);
        }
        MonoStmt::LocalFunction(f) => {
            for instance in &f.instances {
                let mut instance_bound = bound.clone();
                instance_bound.extend(param_bound(instance.sig.params.len()));
                collect_free_vars(&instance.body.node, &instance_bound, inner, out, seen);
            }
        }
        // top level functions don't capture anything.
        MonoStmt::Function(_) => {}
        MonoStmt::Block(stmts) => {
            let defs = local_scope_instances(stmts);
            let mut nested_inner = inner.clone();
            nested_inner.extend(defs.iter().copied());
            for stmt in stmts {
                collect_stmt_free_vars(stmt, bound, &nested_inner, out, seen);
            }
        }
    }
}

fn pattern_symbols(pattern: &Located<Pat>, out: &mut HashSet<VarKey>) {
    match &pattern.node {
        Pat::Any | Pat::EmptyList | Pat::Lit(_) | Pat::Ctor { .. } => {}
        Pat::Param(sym) => {
            out.insert(VarKey::Value(*sym));
        }
        Pat::Cons { x, xs } => {
            pattern_symbols(x, out);
            pattern_symbols(xs, out);
        }
        Pat::Group { patterns } => {
            for p in patterns {
                pattern_symbols(p, out);
            }
        }
    }
}

/// Returns the type remaining after applying `n` curried parameters.
fn ret_after(mut ty: &MonoType, n: usize) -> &MonoType {
    for _ in 0..n {
        let MonoType::Arrow { ret, .. } = ty else {
            break;
        };
        ty = ret;
    }
    ty
}

fn mono_type_size(ty: &MonoType) -> usize {
    match ty {
        MonoType::Arrow { param, ret } => 1 + mono_type_size(param) + mono_type_size(ret),
        MonoType::List { elements } => 1 + mono_type_size(elements),
        MonoType::Named(_, args) => 1 + args.iter().map(mono_type_size).sum::<usize>(),
        MonoType::Bool | MonoType::Float | MonoType::Int | MonoType::Str | MonoType::Unit => 1,
    }
}
