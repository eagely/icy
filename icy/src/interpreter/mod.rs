pub mod builtins;

pub mod env;

pub use env::Env;

use crate::{
    diagnostics::{ErrorKind, Result, Warning},
    err, error,
    model::{
        Lit, Located, Pat, TypedClause, TypedExpr, TypedExprKind, UnaryOp,
        Value::{self},
        ops::BinOp,
        typed_stmt::TypedStmt,
        value::ThunkState,
    },
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    mem::take,
    path::Path,
    rc::Rc,
};

pub struct Interpreter {
    env: Rc<RefCell<Env>>,
    deps: HashMap<Rc<Path>, Rc<HashMap<String, Value>>>,
    warnings: Vec<Warning>,
    private_names: HashSet<String>,
}

pub struct InterpreterResult {
    pub exports: HashMap<String, Value>,
    pub warnings: Vec<Warning>,
}

impl Interpreter {
    pub fn new(env: Rc<RefCell<Env>>, deps: HashMap<Rc<Path>, Rc<HashMap<String, Value>>>) -> Self {
        Self {
            env,
            deps,
            warnings: Vec::new(),
            private_names: HashSet::new(),
        }
    }

    pub fn interpret(&mut self, stmts: Vec<Located<TypedStmt>>) -> Result<InterpreterResult> {
        for stmt in stmts {
            self.execute(stmt)?;
        }
        let idents = take(&mut self.env.borrow_mut().idents);
        Ok(InterpreterResult {
            exports: idents
                .into_iter()
                .filter(|(name, _)| !self.private_names.contains(name))
                .collect(),
            warnings: take(&mut self.warnings),
        })
    }

    fn execute(&mut self, stmt: Located<TypedStmt>) -> Result<()> {
        match stmt.node {
            TypedStmt::FunctionDefinition {
                name,
                clauses,
                ty: _,
            } => {
                let env = Env::child_of(self.env.clone());
                self.env.borrow_mut().set(
                    name.node,
                    Value::Function {
                        clauses: Rc::new(clauses),
                        args: Vec::new(),
                        env,
                    },
                );
                Ok(())
            }
            TypedStmt::Expr { expr } => {
                self.evaluate(expr)?;
                Ok(())
            }
            TypedStmt::Impure { stmts } => {
                let old_env = self.env.clone();
                let function_env = Env::child_of(self.env.clone());

                self.env = function_env;
                for stmt in stmts {
                    self.execute(stmt)?;
                }
                self.env = old_env;

                Ok(())
            }
            TypedStmt::Use { path, name, public } => {
                let exports = self.deps.get(&path.node).cloned().ok_or_else(|| {
                    error!(
                        ErrorKind::ModuleNotFound,
                        path.loc,
                        format!("Internal error: module {:?} not found in deps", path.node),
                    )
                })?;
                self.env.borrow_mut().set(
                    name.node.clone(),
                    Value::Module {
                        path: path.node,
                        exports,
                    },
                );

                if !public {
                    self.private_names.insert(name.node);
                }

                Ok(())
            }
            TypedStmt::VariableDefinition { name, body } => {
                let value = self.evaluate(body)?;
                self.env.borrow_mut().set(name.node, value);
                Ok(())
            }
        }
    }

    fn match_row(
        &mut self,
        patterns: &[Located<Pat>],
        args: &[Value],
        bound: &mut HashMap<String, Value>,
    ) -> Result<bool> {
        for (pattern, arg) in patterns.iter().zip(args) {
            if !self.match_pattern(&pattern.node, arg.clone(), bound)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn match_pattern(
        &mut self,
        pattern: &Pat,
        value: Value,
        bound: &mut HashMap<String, Value>,
    ) -> Result<bool> {
        match &pattern {
            Pat::Any => Ok(true),
            Pat::EmptyList => {
                let forced = self.force(value)?;
                Ok(matches!(forced, Value::List { elements } if elements.is_empty()))
            }
            Pat::Param { name } => {
                bound.insert(name.clone(), value);
                Ok(true)
            }
            Pat::Lit { value: lit } => {
                let forced = self.force(value)?;
                Ok(match (lit, &forced) {
                    (
                        Lit::Bool(a),
                        Value::Lit {
                            value: Lit::Bool(b),
                        },
                    ) => a == b,
                    (
                        Lit::Float(a),
                        Value::Lit {
                            value: Lit::Float(b),
                        },
                    ) => a == b,
                    (Lit::Int(a), Value::Lit { value: Lit::Int(b) }) => a == b,
                    (Lit::Str(a), Value::Lit { value: Lit::Str(b) }) => a == b,
                    _ => false,
                })
            }
            Pat::Cons { x, xs } => {
                let forced = self.force(value)?;
                match forced {
                    Value::List { mut elements } if !elements.is_empty() => {
                        let head = elements.remove(0);
                        let tail = Value::List { elements };
                        Ok(self.match_pattern(&x.node, head, bound)?
                            && self.match_pattern(&xs.node, tail, bound)?)
                    }
                    _ => Ok(false),
                }
            }
            Pat::Group { patterns } => {
                for alt in patterns {
                    let mut alt_bound = HashMap::new();
                    if self.match_pattern(&alt.node, value.clone(), &mut alt_bound)? {
                        bound.extend(alt_bound);
                        return Ok(true);
                    }
                }
                Ok(false)
            }
        }
    }

    fn evaluate(&mut self, expr: Located<TypedExpr>) -> Result<Value> {
        match expr.node.kind {
            TypedExprKind::Unary { op: operator, expr } => self.evaluate_unary(operator, *expr),
            TypedExprKind::Binary {
                left,
                op: operator,
                right,
            } => self.evaluate_binary(*left, operator, *right),
            TypedExprKind::Call {
                function,
                arg: argument,
            } => self.evaluate_call(*function, *argument),
            TypedExprKind::Ident { name: token } => self.evaluate_ident(token),
            TypedExprKind::If {
                branches,
                otherwise,
            } => self.evaluate_if(branches, *otherwise),
            TypedExprKind::Lambda { pattern, body } => self.evaluate_lambda(pattern, *body),
            TypedExprKind::Lit { value } => Ok(Value::Lit { value: value.node }),
            TypedExprKind::List { elements } => self.evaluate_list(elements),
            TypedExprKind::Member { receiver, field } => self.evaluate_member(*receiver, field),
        }
    }

    fn evaluate_unary(
        &mut self,
        operator: Located<UnaryOp>,
        expr: Located<TypedExpr>,
    ) -> Result<Value> {
        let value = self.evaluate(expr)?;
        let value = self.force(value)?;
        match operator.node {
            UnaryOp::Not => match value {
                Value::Lit {
                    value: Lit::Bool(b),
                } => Ok(Value::Lit {
                    value: Lit::Bool(!b),
                }),
                _ => unreachable!(),
            },
            UnaryOp::Neg => match value {
                Value::Lit { value: Lit::Int(i) } => Ok(Value::Lit {
                    value: Lit::Int(-i),
                }),
                _ => unreachable!(),
            },
        }
    }

    fn evaluate_binary(
        &mut self,
        left: Located<TypedExpr>,
        operator: Located<BinOp>,
        right: Located<TypedExpr>,
    ) -> Result<Value> {
        let l = self.evaluate(left)?;
        let l = self.force(l)?;
        let r = self.evaluate(right)?;
        let r = self.force(r)?;
        let loc = operator.loc;

        let lit = |v| Value::Lit { value: v };

        match (operator.node, l, r) {
            (BinOp::Add, Value::Lit { value: Lit::Int(l) }, Value::Lit { value: Lit::Int(r) }) => l
                .checked_add(r)
                .map(Lit::Int)
                .map(lit)
                .ok_or_else(|| error!(ErrorKind::Overflow, loc)),

            (BinOp::Sub, Value::Lit { value: Lit::Int(l) }, Value::Lit { value: Lit::Int(r) }) => l
                .checked_sub(r)
                .map(Lit::Int)
                .map(lit)
                .ok_or_else(|| error!(ErrorKind::Overflow, loc)),

            (BinOp::Mul, Value::Lit { value: Lit::Int(l) }, Value::Lit { value: Lit::Int(r) }) => l
                .checked_mul(r)
                .map(Lit::Int)
                .map(lit)
                .ok_or_else(|| error!(ErrorKind::Overflow, loc)),

            (BinOp::Pow, Value::Lit { value: Lit::Int(l) }, Value::Lit { value: Lit::Int(r) }) => {
                let exp = match u32::try_from(r) {
                    Ok(exp) => exp,
                    Err(_) if (0..=1).contains(&l) => return Ok(lit(Lit::Int(l))),
                    Err(_) if r > 0 => return err!(ErrorKind::Overflow, loc, "Exponent too large"),
                    Err(_) => {
                        return err!(
                            ErrorKind::InvalidArguments,
                            loc,
                            "Exponent must be non-negative"
                        );
                    }
                };
                l.checked_pow(exp)
                    .map(Lit::Int)
                    .map(lit)
                    .ok_or_else(|| error!(ErrorKind::Overflow, loc))
            }

            (BinOp::Div, Value::Lit { value: Lit::Int(l) }, Value::Lit { value: Lit::Int(r) }) => {
                if r == 0 {
                    err!(ErrorKind::DivisionByZero, loc)
                } else {
                    Ok(lit(Lit::Int(l / r)))
                }
            }

            (BinOp::Mod, Value::Lit { value: Lit::Int(l) }, Value::Lit { value: Lit::Int(r) }) => {
                if r == 0 {
                    err!(ErrorKind::DivisionByZero, loc)
                } else {
                    Ok(lit(Lit::Int(l % r)))
                }
            }

            (BinOp::And, Value::Lit { value: Lit::Int(l) }, Value::Lit { value: Lit::Int(r) }) => {
                Ok(lit(Lit::Int(l & r)))
            }
            (
                BinOp::And,
                Value::Lit {
                    value: Lit::Bool(l),
                },
                Value::Lit {
                    value: Lit::Bool(r),
                },
            ) => Ok(lit(Lit::Bool(l & r))),

            (BinOp::Or, Value::Lit { value: Lit::Int(l) }, Value::Lit { value: Lit::Int(r) }) => {
                Ok(lit(Lit::Int(l | r)))
            }
            (
                BinOp::Or,
                Value::Lit {
                    value: Lit::Bool(l),
                },
                Value::Lit {
                    value: Lit::Bool(r),
                },
            ) => Ok(lit(Lit::Bool(l | r))),

            (BinOp::Xor, Value::Lit { value: Lit::Int(l) }, Value::Lit { value: Lit::Int(r) }) => {
                Ok(lit(Lit::Int(l ^ r)))
            }
            (
                BinOp::Xor,
                Value::Lit {
                    value: Lit::Bool(l),
                },
                Value::Lit {
                    value: Lit::Bool(r),
                },
            ) => Ok(lit(Lit::Bool(l ^ r))),

            (BinOp::Eq, Value::Lit { value: a }, Value::Lit { value: b }) => {
                Ok(lit(Lit::Bool(a == b)))
            }

            (BinOp::Ne, Value::Lit { value: a }, Value::Lit { value: b }) => {
                Ok(lit(Lit::Bool(a != b)))
            }

            (BinOp::Gt, Value::Lit { value: Lit::Int(l) }, Value::Lit { value: Lit::Int(r) }) => {
                Ok(lit(Lit::Bool(l > r)))
            }
            (
                BinOp::Gt,
                Value::Lit {
                    value: Lit::Bool(l),
                },
                Value::Lit {
                    value: Lit::Bool(r),
                },
            ) => Ok(lit(Lit::Bool(l && !r))),

            (BinOp::Ge, Value::Lit { value: Lit::Int(l) }, Value::Lit { value: Lit::Int(r) }) => {
                Ok(lit(Lit::Bool(l >= r)))
            }
            (
                BinOp::Ge,
                Value::Lit {
                    value: Lit::Bool(l),
                },
                Value::Lit {
                    value: Lit::Bool(r),
                },
            ) => Ok(lit(Lit::Bool(l >= r))),

            (BinOp::Lt, Value::Lit { value: Lit::Int(l) }, Value::Lit { value: Lit::Int(r) }) => {
                Ok(lit(Lit::Bool(l < r)))
            }
            (
                BinOp::Lt,
                Value::Lit {
                    value: Lit::Bool(l),
                },
                Value::Lit {
                    value: Lit::Bool(r),
                },
            ) => Ok(lit(Lit::Bool(!l & r))),

            (BinOp::Le, Value::Lit { value: Lit::Int(l) }, Value::Lit { value: Lit::Int(r) }) => {
                Ok(lit(Lit::Bool(l <= r)))
            }
            (
                BinOp::Le,
                Value::Lit {
                    value: Lit::Bool(l),
                },
                Value::Lit {
                    value: Lit::Bool(r),
                },
            ) => Ok(lit(Lit::Bool(l <= r))),

            (BinOp::Add, Value::Lit { value: Lit::Str(l) }, Value::Lit { value: Lit::Str(r) }) => {
                Ok(lit(Lit::Str(l + &r)))
            }

            (op, left, right) => err!(
                ErrorKind::InvalidArguments,
                loc,
                format!("{left:?} and {right:?} have invalid types for {op:?}"),
            ),
        }
    }

    fn evaluate_call(
        &mut self,
        function: Located<TypedExpr>,
        argument: Located<TypedExpr>,
    ) -> Result<Value> {
        let loc = function.loc.clone();
        let function_value = self.evaluate(function)?;

        match self.force(function_value)? {
            Value::Function {
                clauses,
                mut args,
                env,
            } => {
                let arg_thunk = Value::Thunk {
                    state: Rc::new(RefCell::new(ThunkState::Unevaluated {
                        expr: argument,
                        env: self.env.clone(),
                    })),
                };
                args.push(arg_thunk);

                let arity = clauses[0].patterns.len();
                if args.len() < arity {
                    return Ok(Value::Function { clauses, args, env });
                }
                let old_env = self.env.clone();
                for clause in clauses.iter() {
                    let mut bound = HashMap::new();
                    if self.match_row(&clause.patterns, &args, &mut bound)? {
                        let call_env = Env::child_of(env.clone());
                        for (name, value) in bound {
                            call_env.borrow_mut().set(name, value);
                        }
                        self.env = call_env;
                        let res = self.evaluate(clause.body.clone());
                        self.env = old_env;
                        return res;
                    }
                }

                self.env = old_env;
                err!(
                    ErrorKind::InvalidArguments,
                    loc,
                    "No clause matched the given argument",
                )
            }
            Value::BuiltinFunction { function } => function.call(self.evaluate(argument)?, loc),
            _ => err!(
                ErrorKind::ExpectedExpr,
                loc,
                "Tried to invoke a non-function type",
            ),
        }
    }

    fn evaluate_ident(&mut self, name: Located<String>) -> Result<Value> {
        let value = self.env.borrow().get(&name.node, &name.loc)?;

        if let Value::BuiltinAction { effect } = value {
            return effect.call(name.loc.clone());
        }
        self.force(value)
    }

    fn evaluate_if(
        &mut self,
        branches: Vec<(Located<TypedExpr>, Located<TypedExpr>)>,
        otherwise: Located<TypedExpr>,
    ) -> Result<Value> {
        for (condition, expr) in branches {
            let value = self.evaluate(condition)?;
            if matches!(
                self.force(value)?,
                Value::Lit {
                    value: Lit::Bool(true)
                }
            ) {
                return self.evaluate(expr);
            }
        }
        self.evaluate(otherwise)
    }

    fn evaluate_lambda(&self, pattern: Located<Pat>, body: Located<TypedExpr>) -> Result<Value> {
        Ok(Value::Function {
            clauses: Rc::new(vec![TypedClause {
                patterns: vec![pattern],
                body,
            }]),
            args: Vec::new(),
            env: Env::child_of(self.env.clone()),
        })
    }

    fn evaluate_list(&mut self, elements: Vec<Located<TypedExpr>>) -> Result<Value> {
        Ok(Value::List {
            elements: elements
                .into_iter()
                .map(|e| Value::Thunk {
                    state: Rc::new(RefCell::new(ThunkState::Unevaluated {
                        expr: e,
                        env: self.env.clone(),
                    })),
                })
                .collect::<Vec<_>>(),
        })
    }

    fn evaluate_member(
        &mut self,
        receiver: Located<TypedExpr>,
        field: Located<String>,
    ) -> Result<Value> {
        let loc = receiver.loc.clone();
        match *Box::new(self.evaluate(receiver)?) {
            Value::Module { path, exports } => exports.get(&field.node).cloned().ok_or_else(|| {
                error!(
                    ErrorKind::ModuleNotFound,
                    loc,
                    format!("No '{}' exported from module {path:?}", field.node),
                )
            }),
            other => {
                return err!(
                    ErrorKind::UnsupportedExpr,
                    loc,
                    format!("Cannot access '.{}' on type {other}", field.node)
                );
            }
        }
    }

    fn force(&mut self, value: Value) -> Result<Value> {
        match value {
            Value::Thunk { state } => {
                let (expr, env) = match &*state.borrow() {
                    ThunkState::Evaluated { value } => return Ok(*value.clone()),
                    ThunkState::Unevaluated { expr, env } => (expr.clone(), env.clone()),
                };

                let old_env = self.env.clone();
                self.env = env;
                let value = self.evaluate(expr)?;
                self.env = old_env;
                let value = self.force(value)?;

                *state.borrow_mut() = ThunkState::Evaluated {
                    value: Box::new(value.clone()),
                };

                Ok(value)
            }
            other => Ok(other),
        }
    }
}
