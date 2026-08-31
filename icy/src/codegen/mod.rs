use crate::{
    diagnostics::{ErrorKind, Result},
    error,
    model::{
        Lit, Loc, Located, Pat, Ty, TypedExpr, TypedExprKind, UnaryOp, ops::BinOp,
        typed_stmt::TypedStmt,
    },
};
use inkwell::{
    basic_block::BasicBlock,
    builder::Builder,
    context::Context,
    module::Module,
    types::{BasicType as _, BasicTypeEnum},
    values::{BasicValueEnum, FunctionValue, PointerValue},
};
use std::{collections::HashMap, rc::Rc};

pub mod emit;

pub struct Codegen<'ctx> {
    ctx: &'ctx Context,
    module: Module<'ctx>,
    builder: Builder<'ctx>,
    vars: HashMap<String, (PointerValue<'ctx>, BasicTypeEnum<'ctx>)>,
    current_fn: FunctionValue<'ctx>,
    functions: HashMap<String, (FunctionValue<'ctx>, usize)>,
}

impl<'ctx> Codegen<'ctx> {
    pub fn new(ctx: &'ctx Context, module_name: &str) -> Self {
        let module = ctx.create_module(module_name);
        let builder = ctx.create_builder();

        let fn_main = module.add_function("main", ctx.i32_type().fn_type(&[], false), None);
        let entry = ctx.append_basic_block(fn_main, "entry");
        builder.position_at_end(entry);

        Codegen {
            ctx,
            module,
            builder,
            vars: HashMap::new(),
            current_fn: fn_main,
            functions: HashMap::new(),
        }
    }

    pub fn codegen(&mut self, stmts: &[Located<TypedStmt>]) -> Result<()> {
        for stmt in stmts {
            if let TypedStmt::FunctionDefinition {
                name, clauses, ty, ..
            } = &stmt.node
            {
                let arity = clauses[0].patterns.len();
                let param_tys = self.fn_arg_types(ty, arity);
                let param_types: Vec<_> = param_tys
                    .iter()
                    .map(|t| self.llvm_type_of(t).into())
                    .collect();
                let ret_ty = self.fn_ret_type(ty, arity);
                let fn_ty = self.llvm_type_of(&ret_ty).fn_type(&param_types, false);
                let func_val = self.module.add_function(&name.node, fn_ty, None);
                self.functions.insert(name.node.clone(), (func_val, arity));
            }
        }

        for stmt in stmts {
            self.codegen_stmt(stmt)?;
        }

        Ok(())
    }

    pub fn codegen_stmt(&mut self, stmt: &Located<TypedStmt>) -> Result<()> {
        let loc = stmt.loc.clone();
        match &stmt.node {
            TypedStmt::VariableDefinition { name, body } => {
                let val = self.codegen_expr(body)?;
                let ty = self.llvm_type_of(&body.node.ty);
                let slot = self.build_entry_alloca(&name.node, ty, loc.clone())?;
                self.builder
                    .build_store(slot, val)
                    .map_err(|e| error!(ErrorKind::BuilderError, loc, e.to_string()))?;
                self.vars.insert(name.node.clone(), (slot, ty));
                Ok(())
            }

            TypedStmt::Expr { expr } => {
                self.codegen_expr(expr)?;
                Ok(())
            }

            TypedStmt::Use { .. } => Ok(()),

            TypedStmt::FunctionDefinition {
                name, clauses, ty, ..
            } => {
                let (func_val, arity) = self.functions[&name.node];

                let saved_vars = std::mem::take(&mut self.vars);
                let saved_fn = self.current_fn;
                let saved_block = self.builder.get_insert_block();

                let result = self.codegen_function_body(func_val, arity, clauses, ty, &loc);

                self.vars = saved_vars;
                self.current_fn = saved_fn;
                if let Some(bb) = saved_block {
                    self.builder.position_at_end(bb);
                }

                result
            }

            TypedStmt::Impure { stmts } => {
                for s in stmts {
                    self.codegen_stmt(s)?;
                }
                Ok(())
            }
        }
    }

    fn codegen_function_body(
        &mut self,
        func_val: FunctionValue<'ctx>,
        arity: usize,
        clauses: &[crate::model::TypedClause],
        ty: &Ty,
        loc: &Rc<Loc>,
    ) -> Result<()> {
        let err = |e: inkwell::builder::BuilderError| {
            error!(ErrorKind::BuilderError, loc.clone(), e.to_string())
        };

        self.current_fn = func_val;

        let param_tys = self.fn_arg_types(ty, arity);
        let entry = self.ctx.append_basic_block(func_val, "entry");
        self.builder.position_at_end(entry);

        let args: Vec<BasicValueEnum<'ctx>> = (0..arity)
            .map(|i| func_val.get_nth_param(i as u32).unwrap())
            .collect();

        let fail_bb = self.ctx.append_basic_block(func_val, "clauses.fail");

        let clause_bbs: Vec<BasicBlock<'ctx>> = (0..clauses.len())
            .map(|i| self.ctx.append_basic_block(func_val, &format!("clause{i}")))
            .collect();

        self.builder
            .build_unconditional_branch(clause_bbs.first().copied().unwrap_or(fail_bb))
            .map_err(err)?;

        for (i, clause) in clauses.iter().enumerate() {
            self.builder.position_at_end(clause_bbs[i]);
            let next_bb = clause_bbs.get(i + 1).copied().unwrap_or(fail_bb);

            for (pat, (arg_val, arg_ty)) in clause
                .patterns
                .iter()
                .zip(args.iter().zip(param_tys.iter()))
            {
                self.codegen_pattern_match(pat, *arg_val, arg_ty, next_bb)?;
            }

            let ret_val = self.codegen_expr(&clause.body)?;
            self.builder.build_return(Some(&ret_val)).map_err(err)?;
        }

        self.builder.position_at_end(fail_bb);
        self.builder.build_unreachable().map_err(err)?;

        Ok(())
    }

    pub fn codegen_expr(&mut self, expr: &Located<TypedExpr>) -> Result<BasicValueEnum<'ctx>> {
        let loc = expr.loc.clone();
        match &expr.node.kind {
            TypedExprKind::Lit { value } => self.codegen_literal(&value.node, loc),

            TypedExprKind::Ident { name } => {
                let (slot, ty) = *self
                    .vars
                    .get(&name.node)
                    .ok_or_else(|| error!(ErrorKind::InvalidIdentifier, loc.clone()))?;
                self.builder
                    .build_load(ty, slot, &name.node)
                    .map_err(|e| error!(ErrorKind::BuilderError, loc, e.to_string()))
            }

            TypedExprKind::Unary { op, expr: operand } => {
                let val = self.codegen_expr(operand)?;
                self.codegen_unaryop(&op.node, val, &operand.node.ty, loc)
            }

            TypedExprKind::Binary { left, op, right } => {
                let lval = self.codegen_expr(left)?;
                let rval = self.codegen_expr(right)?;
                self.codegen_binop(&op.node, lval, rval, &left.node.ty, loc)
            }

            TypedExprKind::If {
                branches,
                otherwise,
            } => self.codegen_if(branches, otherwise, expr.node.ty.clone(), loc),

            TypedExprKind::Call { function, arg } => self.codegen_call(function, arg, loc),
            TypedExprKind::Lambda { .. }
            | TypedExprKind::List { .. }
            | TypedExprKind::Member { .. } => todo!(),
        }
    }

    fn codegen_call(
        &mut self,
        function: &Located<TypedExpr>,
        arg: &Located<TypedExpr>,
        loc: Rc<Loc>,
    ) -> Result<BasicValueEnum<'ctx>> {
        let err = |e: inkwell::builder::BuilderError| {
            error!(ErrorKind::BuilderError, loc.clone(), e.to_string())
        };

        let mut args_rev = vec![arg];
        let mut cur_func = function;

        loop {
            match &cur_func.node.kind {
                TypedExprKind::Call {
                    function: inner_fn,
                    arg: inner_arg,
                } => {
                    args_rev.push(inner_arg.as_ref());
                    cur_func = inner_fn.as_ref();
                }
                TypedExprKind::Ident { name } => {
                    let func_name = &name.node;

                    let (func_val, arity) =
                        if let Some(&(func, arity)) = self.functions.get(func_name) {
                            (func, arity)
                        } else if let Some(func) = self.module.get_function(func_name) {
                            (func, func.count_params() as usize)
                        } else {
                            return Err(error!(
                                ErrorKind::InvalidIdentifier,
                                loc.clone(),
                                format!("Unknown function '{func_name}'")
                            ));
                        };

                    if args_rev.len() != arity {
                        return Err(error!(
                            ErrorKind::TypeMismatch,
                            loc,
                            format!(
                                "Function '{func_name}' expects {arity} argument(s), but {} were provided",
                                args_rev.len()
                            )
                        ));
                    }

                    let mut args = Vec::with_capacity(arity);
                    for arg_expr in args_rev.iter().rev() {
                        let arg_val = self.codegen_expr(arg_expr)?;
                        args.push(arg_val.into());
                    }

                    return self
                        .builder
                        .build_call(func_val, &args, "calltmp")
                        .map_err(err)
                        .map(|call| call.try_as_basic_value().unwrap_basic());
                }
                _ => {
                    todo!("closures")
                }
            }
        }
    }

    fn codegen_pattern_match(
        &mut self,
        pattern: &Located<Pat>,
        value: BasicValueEnum<'ctx>,
        value_ty: &Ty,
        fail_bb: BasicBlock<'ctx>,
    ) -> Result<()> {
        let loc = pattern.loc.clone();
        match &pattern.node {
            Pat::Any => Ok(()),

            Pat::Param { name } => {
                let ty = self.llvm_type_of(value_ty);
                let slot = self.build_entry_alloca(name, ty, loc.clone())?;
                self.builder
                    .build_store(slot, value)
                    .map_err(|e| error!(ErrorKind::BuilderError, loc, e.to_string()))?;
                self.vars.insert(name.clone(), (slot, ty));
                Ok(())
            }

            Pat::Lit { value: lit } => {
                let lit_val = self.codegen_literal(lit, loc.clone())?;
                let eq = self.codegen_binop(&BinOp::Eq, value, lit_val, value_ty, loc.clone())?;
                let ok_bb = self.ctx.append_basic_block(self.current_fn, "pat.ok");
                self.builder
                    .build_conditional_branch(eq.into_int_value(), ok_bb, fail_bb)
                    .map_err(|e| error!(ErrorKind::BuilderError, loc, e.to_string()))?;
                self.builder.position_at_end(ok_bb);
                Ok(())
            }

            Pat::Cons { .. } => todo!("list patterns — not in scope yet"),
            Pat::EmptyList => todo!(),
            Pat::Group { .. } => todo!(),
        }
    }

    fn fn_arg_types(&self, ty: &Ty, arity: usize) -> Vec<Ty> {
        let mut cur = ty;
        let mut out = Vec::with_capacity(arity);
        for _ in 0..arity {
            match cur {
                Ty::Arrow { param, ret } => {
                    out.push((**param).clone());
                    cur = ret;
                }
                _ => panic!("arity mismatch: ty has fewer arrows than clause arity"),
            }
        }
        out
    }

    fn fn_ret_type(&self, ty: &Ty, arity: usize) -> Ty {
        let mut cur = ty;
        for _ in 0..arity {
            match cur {
                Ty::Arrow { param: _, ret } => cur = ret,
                _ => panic!("arity mismatch"),
            }
        }
        cur.clone()
    }

    fn llvm_type_of(&self, ty: &Ty) -> BasicTypeEnum<'ctx> {
        match ty {
            Ty::Int => self.ctx.i64_type().into(),
            Ty::Bool => self.ctx.bool_type().into(),
            Ty::Float => self.ctx.f64_type().into(),
            Ty::Var(_) => {
                eprintln!("warning: codegen placeholder — unresolved type var defaulted to Int");
                self.ctx.i64_type().into()
            }
            other => unimplemented!("llvm_type_of: no lowering for {other:?}"),
        }
    }

    fn codegen_literal(&mut self, lit: &Lit, loc: Rc<Loc>) -> Result<BasicValueEnum<'ctx>> {
        match lit {
            Lit::Int(n) => Ok(self.ctx.i64_type().const_int(*n as u64, true).into()),
            Lit::Bool(b) => Ok(self.ctx.bool_type().const_int(*b as u64, false).into()),
            Lit::Float(f) => Ok(self.ctx.f64_type().const_float(*f).into()),
            Lit::Str(_) => todo!("string codegen"),
        }
    }

    fn build_entry_alloca(
        &self,
        name: &str,
        ty: BasicTypeEnum<'ctx>,
        loc: Rc<Loc>,
    ) -> Result<PointerValue<'ctx>> {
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
            .map_err(|e| error!(ErrorKind::BuilderError, loc, e.to_string()))
    }

    fn codegen_unaryop(
        &self,
        op: &UnaryOp,
        val: BasicValueEnum<'ctx>,
        operand_ty: &Ty,
        loc: Rc<Loc>,
    ) -> Result<BasicValueEnum<'ctx>> {
        let err = |e: inkwell::builder::BuilderError| {
            error!(ErrorKind::BuilderError, loc.clone(), e.to_string())
        };

        match (op, operand_ty) {
            (UnaryOp::Neg, Ty::Int) => {
                let v = val.into_int_value();
                self.builder
                    .build_int_neg(v, "negtmp")
                    .map(Into::into)
                    .map_err(err)
            }
            (UnaryOp::Neg, Ty::Float) => {
                let v = val.into_float_value();
                self.builder
                    .build_float_neg(v, "fnegtmp")
                    .map(Into::into)
                    .map_err(err)
            }
            (UnaryOp::Not, Ty::Bool) => {
                let v = val.into_int_value();
                self.builder
                    .build_not(v, "nottmp")
                    .map(Into::into)
                    .map_err(err)
            }
            (op, ty) => {
                unreachable!("unary op {op:?} on {ty:?} — should've been rejected by checker")
            }
        }
    }

    fn codegen_binop(
        &self,
        op: &BinOp,
        lhs: BasicValueEnum<'ctx>,
        rhs: BasicValueEnum<'ctx>,
        operand_ty: &Ty,
        loc: Rc<Loc>,
    ) -> Result<BasicValueEnum<'ctx>> {
        let err = |e: inkwell::builder::BuilderError| {
            error!(ErrorKind::BuilderError, loc.clone(), e.to_string())
        };

        match operand_ty {
            Ty::Int => {
                let l = lhs.into_int_value();
                let r = rhs.into_int_value();
                match op {
                    BinOp::Add => self
                        .builder
                        .build_int_add(l, r, "addtmp")
                        .map(Into::into)
                        .map_err(err),
                    BinOp::Sub => self
                        .builder
                        .build_int_sub(l, r, "subtmp")
                        .map(Into::into)
                        .map_err(err),
                    BinOp::Mul => self
                        .builder
                        .build_int_mul(l, r, "multmp")
                        .map(Into::into)
                        .map_err(err),
                    BinOp::Div => self
                        .builder
                        .build_int_signed_div(l, r, "divtmp")
                        .map(Into::into)
                        .map_err(err),
                    BinOp::Mod => self
                        .builder
                        .build_int_signed_rem(l, r, "modtmp")
                        .map(Into::into)
                        .map_err(err),
                    BinOp::Eq => self
                        .builder
                        .build_int_compare(inkwell::IntPredicate::EQ, l, r, "eqtmp")
                        .map(Into::into)
                        .map_err(err),
                    BinOp::Ne => self
                        .builder
                        .build_int_compare(inkwell::IntPredicate::NE, l, r, "netmp")
                        .map(Into::into)
                        .map_err(err),
                    BinOp::Lt => self
                        .builder
                        .build_int_compare(inkwell::IntPredicate::SLT, l, r, "lttmp")
                        .map(Into::into)
                        .map_err(err),
                    BinOp::Le => self
                        .builder
                        .build_int_compare(inkwell::IntPredicate::SLE, l, r, "letmp")
                        .map(Into::into)
                        .map_err(err),
                    BinOp::Gt => self
                        .builder
                        .build_int_compare(inkwell::IntPredicate::SGT, l, r, "gttmp")
                        .map(Into::into)
                        .map_err(err),
                    BinOp::Ge => self
                        .builder
                        .build_int_compare(inkwell::IntPredicate::SGE, l, r, "getmp")
                        .map(Into::into)
                        .map_err(err),
                    _ => todo!("op {op:?} not valid on Int"),
                }
            }
            Ty::Float => {
                let l = lhs.into_float_value();
                let r = rhs.into_float_value();
                match op {
                    BinOp::Add => self
                        .builder
                        .build_float_add(l, r, "addtmp")
                        .map(Into::into)
                        .map_err(err),
                    BinOp::Sub => self
                        .builder
                        .build_float_sub(l, r, "subtmp")
                        .map(Into::into)
                        .map_err(err),
                    BinOp::Mul => self
                        .builder
                        .build_float_mul(l, r, "multmp")
                        .map(Into::into)
                        .map_err(err),
                    BinOp::Div => self
                        .builder
                        .build_float_div(l, r, "divtmp")
                        .map(Into::into)
                        .map_err(err),
                    BinOp::Eq => self
                        .builder
                        .build_float_compare(inkwell::FloatPredicate::OEQ, l, r, "eqtmp")
                        .map(Into::into)
                        .map_err(err),
                    BinOp::Ne => self
                        .builder
                        .build_float_compare(inkwell::FloatPredicate::ONE, l, r, "netmp")
                        .map(Into::into)
                        .map_err(err),
                    BinOp::Lt => self
                        .builder
                        .build_float_compare(inkwell::FloatPredicate::OLT, l, r, "lttmp")
                        .map(Into::into)
                        .map_err(err),
                    BinOp::Le => self
                        .builder
                        .build_float_compare(inkwell::FloatPredicate::OLE, l, r, "letmp")
                        .map(Into::into)
                        .map_err(err),
                    BinOp::Gt => self
                        .builder
                        .build_float_compare(inkwell::FloatPredicate::OGT, l, r, "gttmp")
                        .map(Into::into)
                        .map_err(err),
                    BinOp::Ge => self
                        .builder
                        .build_float_compare(inkwell::FloatPredicate::OGE, l, r, "getmp")
                        .map(Into::into)
                        .map_err(err),
                    _ => todo!("op {op:?} not valid on Float"),
                }
            }
            Ty::Bool => {
                let l = lhs.into_int_value();
                let r = rhs.into_int_value();
                match op {
                    BinOp::And => self
                        .builder
                        .build_and(l, r, "andtmp")
                        .map(Into::into)
                        .map_err(err),
                    BinOp::Or => self
                        .builder
                        .build_or(l, r, "ortmp")
                        .map(Into::into)
                        .map_err(err),
                    BinOp::Eq => self
                        .builder
                        .build_int_compare(inkwell::IntPredicate::EQ, l, r, "eqtmp")
                        .map(Into::into)
                        .map_err(err),
                    BinOp::Ne => self
                        .builder
                        .build_int_compare(inkwell::IntPredicate::NE, l, r, "netmp")
                        .map(Into::into)
                        .map_err(err),
                    _ => todo!("op {op:?} not valid on Bool"),
                }
            }
            other => unreachable!(
                "binary op on non-scalar type {other:?} — should've been rejected by checker"
            ),
        }
    }

    fn codegen_if(
        &mut self,
        branches: &[(Located<TypedExpr>, Located<TypedExpr>)],
        otherwise: &Located<TypedExpr>,
        result_ty: Ty,
        loc: Rc<Loc>,
    ) -> Result<BasicValueEnum<'ctx>> {
        let err = |e: inkwell::builder::BuilderError| {
            error!(ErrorKind::BuilderError, loc.clone(), e.to_string())
        };

        let Some((cond, then_branch)) = branches.first() else {
            return self.codegen_expr(otherwise);
        };

        let cond_val = self.codegen_expr(cond)?.into_int_value();

        let then_bb = self.ctx.append_basic_block(self.current_fn, "then");
        let else_bb = self.ctx.append_basic_block(self.current_fn, "else");
        let merge_bb = self.ctx.append_basic_block(self.current_fn, "ifcont");

        self.builder
            .build_conditional_branch(cond_val, then_bb, else_bb)
            .map_err(err)?;

        self.builder.position_at_end(then_bb);
        let then_val = self.codegen_expr(then_branch)?;
        let then_end_bb = self.builder.get_insert_block().unwrap();
        let then_terminated = then_end_bb.get_terminator().is_some();
        if !then_terminated {
            self.builder
                .build_unconditional_branch(merge_bb)
                .map_err(err)?;
        }

        self.builder.position_at_end(else_bb);
        let else_val =
            self.codegen_if(&branches[1..], otherwise, result_ty.clone(), loc.clone())?;
        let else_end_bb = self.builder.get_insert_block().unwrap();
        let else_terminated = else_end_bb.get_terminator().is_some();
        if !else_terminated {
            self.builder
                .build_unconditional_branch(merge_bb)
                .map_err(err)?;
        }

        self.builder.position_at_end(merge_bb);

        if then_terminated && else_terminated {
            self.builder.build_unreachable().map_err(err)?;
            return Ok(self.llvm_type_of(&result_ty).const_zero());
        }

        let phi = self
            .builder
            .build_phi(self.llvm_type_of(&result_ty), "ifresult")
            .map_err(err)?;

        if !then_terminated {
            phi.add_incoming(&[(&then_val, then_end_bb)]);
        }
        if !else_terminated {
            phi.add_incoming(&[(&else_val, else_end_bb)]);
        }

        Ok(phi.as_basic_value())
    }

    pub fn finish(self) -> Result<Module<'ctx>> {
        let zero = self.ctx.i32_type().const_int(0, false);
        self.builder.build_return(Some(&zero)).map_err(|e| {
            error!(
                ErrorKind::BuilderError,
                Rc::new(Loc { row: 0, col: 0 }),
                e.to_string()
            )
        })?;
        Ok(self.module)
    }
}
