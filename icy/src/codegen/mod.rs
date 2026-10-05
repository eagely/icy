mod emit;

pub use emit::compile_to_executable;
use index_vec::IndexVec;

use crate::{
    diagnostics::{ErrorKind, Result, UnwrapOrIce},
    error,
    model::{BinOp, Lit, Loc, Located, LocatedExt, UnaryOp},
    monomorphizer::{MonoExpr, MonoExprKind, MonoFunction, MonoStmt, MonoTy},
    resolver::SymbolId,
};
use inkwell::{
    AddressSpace,
    builder::Builder,
    context::Context,
    module::{Linkage, Module},
    types::{BasicType as _, BasicTypeEnum},
    values::{BasicValue, BasicValueEnum, FunctionValue, PointerValue},
};
use std::collections::HashMap;

pub fn codegen<'ctx>(
    ctx: &'ctx Context,
    module_name: &str,
    symbols: &IndexVec<SymbolId, Located<String>>,
    stmts: Vec<Located<MonoStmt>>,
) -> Result<Module<'ctx>> {
    let mut cg = Codegen::new(ctx, module_name, symbols);
    cg.codegen(stmts)?;
    Ok(cg.finish())
}

struct Codegen<'sym, 'ctx> {
    ctx: &'ctx Context,
    symbols: &'sym IndexVec<SymbolId, Located<String>>,
    module: Module<'ctx>,
    builder: Builder<'ctx>,
    vars: HashMap<SymbolId, (PointerValue<'ctx>, BasicTypeEnum<'ctx>)>,
    current_fn: FunctionValue<'ctx>,
    str_st: BasicTypeEnum<'ctx>,
    cons_st: BasicTypeEnum<'ctx>,
}

impl<'sym, 'ctx> Codegen<'sym, 'ctx> {
    fn new(
        ctx: &'ctx Context,
        module_name: &str,
        symbols: &'sym IndexVec<SymbolId, Located<String>>,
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

        let ptr_ty = ctx.ptr_type(AddressSpace::default()).into();
        let cons_st = ctx.struct_type(&[ptr_ty, ptr_ty], false).into();

        let cg = Codegen {
            ctx,
            symbols,
            module,
            builder,
            vars: HashMap::new(),
            current_fn: fn_main,
            str_st,
            cons_st,
        };
        cg.declare_runtime_functions();
        cg
    }

    fn mangle(&self, sym: SymbolId, args: &[MonoTy]) -> String {
        let mut s = format!("{}#{}", self.sym_name(sym), sym.index());
        if !args.is_empty() {
            let args: Vec<_> = args.iter().map(ToString::to_string).collect();
            s.push('<');
            s.push_str(&args.join(","));
            s.push('>');
        }
        s
    }

    fn codegen(&mut self, stmts: Vec<Located<MonoStmt>>) -> Result<()> {
        for stmt in &stmts {
            self.declare_functions(stmt)?;
        }
        for stmt in stmts {
            self.codegen_stmt(stmt)?;
        }
        Ok(())
    }

    fn declare_functions(&self, stmt: &Located<MonoStmt>) -> Result<()> {
        match &stmt.node {
            MonoStmt::Expr(_) => (),
            MonoStmt::Function(f) => {
                let param_types: Vec<_> = f
                    .sig
                    .params
                    .iter()
                    .map(|t| self.llvm_type_of(t).into())
                    .collect();
                let fn_ty = self.llvm_type_of(&f.sig.ret).fn_type(&param_types, false);

                self.module
                    .add_function(&self.mangle(f.sym, &f.sig.params), fn_ty, None);
            }
            MonoStmt::Block(stmts) => {
                for s in stmts {
                    self.declare_functions(s)?;
                }
            }
        }
        Ok(())
    }

    fn codegen_stmt(&mut self, stmt: Located<MonoStmt>) -> Result<()> {
        match stmt.node {
            MonoStmt::Expr(expr) => {
                self.codegen_expr(&expr.at(stmt.loc))?;
            }

            MonoStmt::Function(MonoFunction { sym, body, sig }) => {
                self.codegen_function(sym, &sig.params, &body, stmt.loc)?;
            }

            MonoStmt::Block(stmts) => {
                for s in stmts {
                    self.codegen_stmt(s)?;
                }
            }
        }
        Ok(())
    }

    fn codegen_function(
        &mut self,
        sym: SymbolId,
        args: &[MonoTy],
        body: &Located<MonoExpr>,
        loc: Loc,
    ) -> Result<()> {
        let func_val = self
            .module
            .get_function(&self.mangle(sym, args))
            .expect("function should have been declared in the first codegen pass");

        let saved_vars = std::mem::take(&mut self.vars);
        let saved_fn = self.current_fn;
        let saved_block = self.builder.get_insert_block();

        self.current_fn = func_val;
        let entry = self.ctx.append_basic_block(func_val, "entry");
        self.builder.position_at_end(entry);

        let ret_val = self.codegen_expr(body)?;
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

            MonoExprKind::Ident(sym) => Ok(self.codegen_ident(*sym, *loc)),

            MonoExprKind::Instance(_) => todo!(),
            MonoExprKind::Param(i) => Ok(self.codegen_param(*i, *loc)),

            MonoExprKind::LetIn {
                let_sym: let_name,
                let_value,
                in_body,
            } => self.codegen_let_in(*let_name, let_value, in_body, *loc),

            MonoExprKind::Unary { op, expr } => {
                let val = self.codegen_expr(expr)?;
                Ok(self.codegen_unary_op(*op, val, &expr.node.ty, *loc))
            }

            MonoExprKind::Binary { left, op, right } => {
                let lval = self.codegen_expr(left)?;
                let rval = self.codegen_expr(right)?;
                Ok(self.codegen_bin_op(*op, lval, rval, &left.node.ty, *loc))
            }

            MonoExprKind::Call { function, args } => self.codegen_call(function, args, *loc),

            MonoExprKind::If {
                branches,
                otherwise,
            } => self.codegen_branch_chain(branches, Some(otherwise), ty, *loc),

            MonoExprKind::ExhaustiveMatch { branches } => {
                self.codegen_branch_chain(branches, None, ty, *loc)
            }

            MonoExprKind::List { elements } => self.codegen_list_literal(elements, *loc),
            MonoExprKind::IsNil(expr) => self.codegen_is_nil(expr, *loc),
            MonoExprKind::Head(expr) => self.codegen_head(expr, ty, *loc),
            MonoExprKind::Tail(expr) => self.codegen_tail(expr, *loc),

            MonoExprKind::Lambda { .. } => todo!(),
            MonoExprKind::Path { .. } => todo!(),
        }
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

    fn codegen_ident(&self, sym: SymbolId, loc: Loc) -> BasicValueEnum<'ctx> {
        let name = self.sym_name(sym);
        let (slot, ty) = *self
            .vars
            .get(&sym)
            .unwrap_or_ice_with(loc, || format!("unbound identifier `{name}` in codegen"));
        self.builder
            .build_load(ty, slot, name)
            .unwrap_or_ice(loc, "build_load failed")
    }

    fn codegen_param(&self, index: usize, loc: Loc) -> BasicValueEnum<'ctx> {
        self.current_fn
            .get_nth_param(
                u32::try_from(index).unwrap_or_ice(loc, "param index is larger than u32::MAX"),
            )
            .unwrap_or_ice_with(loc, || {
                format!(
                    "param index {index} out of range for arity {}",
                    self.current_fn.count_params()
                )
            })
    }

    fn codegen_let_in(
        &mut self,
        let_sym: SymbolId,
        let_value: &Located<MonoExpr>,
        in_body: &Located<MonoExpr>,
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let val = self.codegen_expr(let_value)?;
        let ty = self.llvm_type_of(&let_value.node.ty);
        let let_name = self.sym_name(let_sym).to_string();
        let slot = self.build_entry_alloca(&let_name, ty, loc);
        self.builder
            .build_store(slot, val)
            .unwrap_or_ice(loc, "build_store failed");

        self.vars.insert(let_sym, (slot, ty));
        let result = self.codegen_expr(in_body);
        self.vars.remove(&let_sym);
        result
    }

    fn codegen_unary_op(
        &self,
        op: UnaryOp,
        val: BasicValueEnum<'ctx>,
        operand_ty: &MonoTy,
        loc: Loc,
    ) -> BasicValueEnum<'ctx> {
        match (op, operand_ty) {
            (UnaryOp::Neg, MonoTy::Int) => {
                let v = val.into_int_value();
                self.builder
                    .build_int_neg(v, "negtmp")
                    .unwrap_or_ice(loc, "build_int_neg failed")
                    .into()
            }
            (UnaryOp::Neg, MonoTy::Float) => {
                let v = val.into_float_value();
                self.builder
                    .build_float_neg(v, "fnegtmp")
                    .unwrap_or_ice(loc, "build_float_neg failed")
                    .into()
            }
            (UnaryOp::Not, MonoTy::Bool) => {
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

    fn codegen_bin_op(
        &self,
        op: BinOp,
        lhs: BasicValueEnum<'ctx>,
        rhs: BasicValueEnum<'ctx>,
        operand_ty: &MonoTy,
        loc: Loc,
    ) -> BasicValueEnum<'ctx> {
        match operand_ty {
            MonoTy::Int => {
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
            MonoTy::Float => {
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
            MonoTy::Bool => {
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
            MonoTy::Str => match op {
                BinOp::Add => {
                    let func = self
                        .module
                        .get_function("str_concat")
                        .unwrap_or_ice(loc, "runtime function `str_concat` isn't declared");
                    let call = self
                        .builder
                        .build_call(func, &[lhs.into(), rhs.into()], "concat")
                        .unwrap_or_ice(loc, "build_call failed");
                    call.try_as_basic_value().unwrap_basic()
                }
                BinOp::Eq => {
                    let func = self
                        .module
                        .get_function("str_eq")
                        .unwrap_or_ice(loc, "runtime function `str_eq` isn't declared");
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
            _ => unimplemented!("bin op on unimplemented type"),
        }
    }

    fn resolve_callee(
        &self,
        function: &Located<MonoExpr>,
        args: &[Located<MonoExpr>],
        loc: Loc,
    ) -> FunctionValue<'ctx> {
        match &function.node.kind {
            MonoExprKind::Instance(instance) => {
                let name = self.mangle(instance.sym, &instance.args);
                self.module.get_function(&name).unwrap_or_ice_with(loc, || {
                    format!("function instance `{name}` was never declared")
                })
            }
            MonoExprKind::Ident(sym) => {
                let arg_tys: Vec<_> = args.iter().map(|a| a.node.ty.clone()).collect();
                self.module
                    .get_function(&self.mangle(*sym, &arg_tys))
                    .or_else(|| self.module.get_function(self.sym_name(*sym)))
                    .unwrap_or_ice_with(loc, || {
                        format!(
                            "function `{}` was not declared and is not a runtime function",
                            self.sym_name(*sym)
                        )
                    })
            }
            _ => todo!("closures"),
        }
    }

    fn codegen_call(
        &mut self,
        function: &Located<MonoExpr>,
        args: &Vec<Located<MonoExpr>>,
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let func_val = self.resolve_callee(function, args, loc);

        let mut arg_vals = Vec::with_capacity(args.len());
        for a in args {
            arg_vals.push(self.codegen_expr(a)?.into());
        }

        Ok(self
            .builder
            .build_call(func_val, &arg_vals, "calltmp")
            .unwrap_or_ice(loc, "build_call failed")
            .try_as_basic_value()
            .unwrap_basic())
    }

    fn codegen_branch_chain(
        &mut self,
        branches: &[(Located<MonoExpr>, Located<MonoExpr>)],
        otherwise: Option<&Located<MonoExpr>>,
        result_ty: &MonoTy,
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
                    Ok(self.llvm_type_of(result_ty).const_zero())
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
                let else_val = self.codegen_branch_chain(rest, otherwise, result_ty, loc)?;
                let else_end_bb = self.builder.get_insert_block().unwrap_or_ice(
                    loc,
                    "builder lost its insertion point after codegen_branch_chain",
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
                    return Ok(self.llvm_type_of(result_ty).const_zero());
                }

                let phi = self
                    .builder
                    .build_phi(self.llvm_type_of(result_ty), "ifresult")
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
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let cons_alloc = self
            .module
            .get_function("cons_alloc")
            .unwrap_or_ice(loc, "runtime function `cons_alloc` isn't declared");

        let mut tail: BasicValueEnum<'ctx> = self
            .ctx
            .ptr_type(AddressSpace::default())
            .const_null()
            .into();
        for e in elements.iter().rev() {
            let val = self.codegen_expr(e)?;
            let boxed = self.box_value(val, &e.node.ty, e.loc);
            let call = self
                .builder
                .build_call(cons_alloc, &[boxed.into(), tail.into()], "cons")
                .unwrap_or_ice(loc, "build_call failed");
            tail = call.try_as_basic_value().unwrap_basic();
        }

        Ok(tail)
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

    fn codegen_head(
        &mut self,
        expr: &Located<MonoExpr>,
        elem_ty: &MonoTy, // type is already in scope in codegen_expr, so no need to re-derive it
        loc: Loc,
    ) -> Result<BasicValueEnum<'ctx>> {
        let list_ptr = self.codegen_expr(expr)?.into_pointer_value();
        let head_field = self
            .builder
            .build_struct_gep(self.cons_st.into_struct_type(), list_ptr, 0, "head_field")
            .unwrap_or_ice(loc, "build_struct_gep failed");
        let boxed_ptr = self
            .builder
            .build_load(
                self.ctx.ptr_type(AddressSpace::default()),
                head_field,
                "head_boxed",
            )
            .unwrap_or_ice(loc, "build_load failed")
            .into_pointer_value();
        Ok(self.unbox_value(boxed_ptr, elem_ty, loc))
    }

    fn codegen_tail(&mut self, expr: &Located<MonoExpr>, loc: Loc) -> Result<BasicValueEnum<'ctx>> {
        let list_ptr = self.codegen_expr(expr)?.into_pointer_value();
        let tail_field = self
            .builder
            .build_struct_gep(self.cons_st.into_struct_type(), list_ptr, 1, "tail_field")
            .unwrap_or_ice(loc, "build_struct_gep failed");
        Ok(self
            .builder
            .build_load(
                self.ctx.ptr_type(AddressSpace::default()),
                tail_field,
                "tail",
            )
            .unwrap_or_ice(loc, "build_load failed"))
    }

    fn box_value(&self, val: BasicValueEnum<'ctx>, ty: &MonoTy, loc: Loc) -> BasicValueEnum<'ctx> {
        // lists are always boxed anyway
        if matches!(ty, MonoTy::List { .. }) {
            return val;
        }

        let fn_name = match ty {
            MonoTy::Bool => "box_bool",
            MonoTy::Int => "box_i64",
            MonoTy::Float => "box_f64",
            MonoTy::Str => "box_str",
            other => unimplemented!("box_value: no boxing fn for {other:?}"),
        };
        let func = self
            .module
            .get_function(fn_name)
            .unwrap_or_ice_with(loc, || {
                format!("runtime function `{fn_name}` isn't declared")
            });

        self.builder
            .build_call(func, &[val.into()], "boxed")
            .unwrap_or_ice(loc, "build_call failed")
            .try_as_basic_value()
            .unwrap_basic()
    }

    fn unbox_value(
        &self,
        boxed_ptr: PointerValue<'ctx>,
        ty: &MonoTy,
        loc: Loc,
    ) -> BasicValueEnum<'ctx> {
        // these types must stay boxed
        if matches!(ty, MonoTy::List { .. }) {
            return boxed_ptr.into();
        }

        self.builder
            .build_load(self.llvm_type_of(ty), boxed_ptr, "unboxed")
            .unwrap_or_ice(loc, "build_load failed")
    }

    fn llvm_type_of(&self, ty: &MonoTy) -> BasicTypeEnum<'ctx> {
        match ty {
            MonoTy::Bool => self.ctx.bool_type().into(),
            MonoTy::Float => self.ctx.f64_type().into(),
            MonoTy::Int => self.ctx.i64_type().into(),
            MonoTy::Str => self.str_st,
            MonoTy::Unit => self.ctx.struct_type(&[], false).into(),
            MonoTy::List { .. } => self.ctx.ptr_type(AddressSpace::default()).into(),
            other => unimplemented!("llvm_type_of: no lowering for {other:?}"),
        }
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
            .expect("function must have an entry block");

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

    fn declare_runtime_functions(&self) {
        let i64_ty = self.ctx.i64_type();
        let ptr_ty = self.ctx.ptr_type(AddressSpace::default());
        let unit_ty = self.ctx.struct_type(&[], false);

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
            "println",
            unit_ty.fn_type(&[self.str_st.into()], false),
            None,
        );

        self.module
            .add_function("print", unit_ty.fn_type(&[self.str_st.into()], false), None);

        self.module.add_function(
            "cons_alloc",
            ptr_ty.fn_type(&[ptr_ty.into(), ptr_ty.into()], false),
            None,
        );

        self.module.add_function(
            "box_bool",
            ptr_ty.fn_type(&[self.ctx.bool_type().into()], false),
            None,
        );

        self.module.add_function(
            "box_f64",
            ptr_ty.fn_type(&[self.ctx.f64_type().into()], false),
            None,
        );

        self.module
            .add_function("box_i64", ptr_ty.fn_type(&[i64_ty.into()], false), None);

        self.module.add_function(
            "box_str",
            ptr_ty.fn_type(&[self.str_st.into()], false),
            None,
        );

        self.module.add_function(
            "int_pow",
            self.ctx
                .i64_type()
                .fn_type(&[i64_ty.into(), i64_ty.into()], false),
            None,
        );
    }

    fn finish(self) -> Module<'ctx> {
        self.build_return_if_unterminated(
            Some(&self.ctx.i32_type().const_int(0, false)),
            Loc::zero(),
        );
        self.module
    }

    fn sym_name(&self, sym: SymbolId) -> &str {
        &self.symbols[sym].node
    }
}
