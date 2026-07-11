pub mod builtins;
pub mod env;

pub use env::Env;

use crate::{
    diagnostics::{Error, ErrorKind, Result, Warning},
    err,
    interpreter::env::EnvBuilder,
    model::{
        Located, Token, TokenKind, TokenValue, TypedExpr, TypedExprKind, Value,
        typed_stmt::TypedStmt,
    },
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    convert::TryInto,
    mem::take,
    path::Path,
    rc::Rc,
};

pub struct Interpreter {
    environment: Rc<RefCell<Env>>,
    deps: HashMap<Rc<Path>, Rc<HashMap<String, Value>>>,
    warnings: Vec<Warning>,
    private_names: HashSet<String>,
}

pub struct InterpreterResult {
    pub exports: HashMap<String, Value>,
    pub warnings: Vec<Warning>,
}

impl Interpreter {
    pub fn new(
        environment: Rc<RefCell<Env>>,
        deps: HashMap<Rc<Path>, Rc<HashMap<String, Value>>>,
    ) -> Self {
        Self {
            environment,
            deps,
            warnings: Vec::new(),
            private_names: HashSet::new(),
        }
    }

    pub fn interpret(&mut self, stmts: Vec<Located<TypedStmt>>) -> Result<InterpreterResult> {
        for stmt in stmts {
            self.execute(stmt)?;
        }
        let identifiers = take(&mut self.environment.borrow_mut().identifiers);
        Ok(InterpreterResult {
            exports: identifiers
                .into_iter()
                .filter(|(name, _)| !self.private_names.contains(name))
                .collect(),
            warnings: take(&mut self.warnings),
        })
    }

    fn execute(&mut self, stmt: Located<TypedStmt>) -> Result<()> {
        match stmt.node {
            TypedStmt::FunctionDeclaration { .. } => {
                todo!()
            }
            TypedStmt::FunctionDefinition {
                name,
                parameter,
                body,
            } => {
                let name: String = name.node.get_identifier_name().ok_or_else(|| {
                    Error::with_help(
                        ErrorKind::InvalidToken,
                        stmt.loc.clone(),
                        "Function name must be an identifier",
                    )
                })?;

                let environment = EnvBuilder::default()
                    .parent(self.environment.clone())
                    .build();
                self.environment.borrow_mut().set(
                    name,
                    Value::Function {
                        parameter,
                        body,
                        env: environment,
                    },
                );
                Ok(())
            }
            TypedStmt::Expr { expr } => {
                self.evaluate(expr)?;
                Ok(())
            }
            TypedStmt::Procedure { name: _, stmts } => {
                let old_environment = self.environment.clone();
                let function_environment = EnvBuilder::default()
                    .parent(self.environment.clone())
                    .build();

                self.environment = function_environment;
                for stmt in stmts {
                    self.execute(stmt)?;
                }
                self.environment = old_environment;

                Ok(())
            }
            TypedStmt::Use { path, name, public } => {
                let exports = self.deps.get(&path.node).cloned().ok_or_else(|| {
                    Error::with_help(
                        ErrorKind::ModuleNotFound,
                        path.loc,
                        format!("Internal error: module {:?} not found in deps", path.node),
                    )
                })?;
                self.environment.borrow_mut().set(
                    name.clone(),
                    Value::Module {
                        path: path.node,
                        exports,
                    },
                );

                if !public {
                    self.private_names.insert(name);
                }

                Ok(())
            }
            TypedStmt::VariableDefinition { name, body } => {
                let name: String = name.node.get_identifier_name().ok_or_else(|| {
                    Error::with_help(
                        ErrorKind::InvalidToken,
                        stmt.loc.clone(),
                        "Function name must be an identifier",
                    )
                })?;

                let value = self.evaluate(body)?;
                self.environment.borrow_mut().set(name, value);
                Ok(())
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
            TypedExprKind::Identifier { token } => self.evaluate_identifier(&token),
            TypedExprKind::If {
                branches,
                otherwise,
            } => self.evaluate_if(branches, *otherwise),
            TypedExprKind::Lambda {
                param: parameter,
                body,
            } => self.evaluate_lambda(parameter, *body),
            TypedExprKind::Literal { token } => (&token).try_into(),
            TypedExprKind::Member { receiver, field } => self.evaluate_member(*receiver, field),
        }
    }

    fn evaluate_unary(
        &mut self,
        operator: Located<Token>,
        expr: Located<TypedExpr>,
    ) -> Result<Value> {
        match operator.node.kind {
            TokenKind::Bang => {
                let value = self.evaluate(expr)?;
                match self.force(value)? {
                    Value::Boolean(b) => Ok(Value::Boolean(!b)),
                    _ => err!(
                        ErrorKind::InvalidArguments,
                        operator.loc,
                        "Invalid type for logical NOT",
                    ),
                }
            }
            TokenKind::Minus => {
                let value = self.evaluate(expr)?;
                match self.force(value)? {
                    Value::Integer(i) => Ok(Value::Integer(-i)),
                    _ => err!(
                        ErrorKind::InvalidArguments,
                        operator.loc,
                        "Invalid type for negation",
                    ),
                }
            }
            _ => err!(
                ErrorKind::UnsupportedExpr,
                operator.loc.clone(),
                format!("Unsupported operator: {:?}", operator.node.kind),
            ),
        }
    }

    fn evaluate_binary(
        &mut self,
        left: Located<TypedExpr>,
        operator: Located<Token>,
        right: Located<TypedExpr>,
    ) -> Result<Value> {
        let left_value = self.evaluate(left)?;
        let right_value = self.evaluate(right)?;
        let left_forced = self.force(left_value)?;
        let right_forced = self.force(right_value)?;

        match (operator.node.kind, left_forced, right_forced) {
            (TokenKind::Plus, Value::Integer(l), Value::Integer(r)) => l
                .checked_add(r)
                .map(Value::Integer)
                .ok_or_else(|| Error::new(ErrorKind::Overflow, operator.loc.clone())),
            (TokenKind::Plus, Value::String(l), Value::String(r)) => Ok(Value::String(l + &r)),

            (TokenKind::Minus, Value::Integer(l), Value::Integer(r)) => l
                .checked_sub(r)
                .map(Value::Integer)
                .ok_or_else(|| Error::new(ErrorKind::Overflow, operator.loc.clone())),

            (TokenKind::Star, Value::Integer(l), Value::Integer(r)) => l
                .checked_mul(r)
                .map(Value::Integer)
                .ok_or_else(|| Error::new(ErrorKind::Overflow, operator.loc.clone())),

            (TokenKind::StarStar, Value::Integer(l), Value::Integer(r)) => {
                let exp = match u32::try_from(r) {
                    Ok(exp) => exp,
                    Err(_) if (0..=1).contains(&l) => return Ok(Value::Integer(l)),
                    Err(_) => {
                        return if r > 0 {
                            err!(ErrorKind::Overflow, operator.loc, "Exponent too large")
                        } else {
                            err!(
                                ErrorKind::InvalidArguments,
                                operator.loc,
                                "Exponent must be non-negative"
                            )
                        };
                    }
                };
                l.checked_pow(exp)
                    .map(Value::Integer)
                    .ok_or_else(|| Error::new(ErrorKind::Overflow, operator.loc.clone()))
            }

            (TokenKind::Slash, Value::Integer(l), Value::Integer(r)) => {
                if r == 0 {
                    err!(ErrorKind::DivisionByZero, operator.loc)
                } else {
                    Ok(Value::Integer(l / r))
                }
            }

            (TokenKind::Percent, Value::Integer(l), Value::Integer(r)) => {
                if r == 0 {
                    err!(ErrorKind::DivisionByZero, operator.loc)
                } else {
                    Ok(Value::Integer(l % r))
                }
            }

            (TokenKind::Ampersand, Value::Integer(l), Value::Integer(r)) => {
                Ok(Value::Integer(l & r))
            }
            (TokenKind::Ampersand, Value::Boolean(l), Value::Boolean(r)) => {
                Ok(Value::Boolean(l & r))
            }

            (TokenKind::Pipe, Value::Integer(l), Value::Integer(r)) => Ok(Value::Integer(l | r)),
            (TokenKind::Pipe, Value::Boolean(l), Value::Boolean(r)) => Ok(Value::Boolean(l | r)),

            (TokenKind::Caret, Value::Integer(l), Value::Integer(r)) => Ok(Value::Integer(l ^ r)),
            (TokenKind::Caret, Value::Boolean(l), Value::Boolean(r)) => Ok(Value::Boolean(l ^ r)),

            (TokenKind::BangEqual, Value::Integer(l), Value::Integer(r)) => {
                Ok(Value::Boolean(l != r))
            }
            (TokenKind::BangEqual, Value::Boolean(l), Value::Boolean(r)) => {
                Ok(Value::Boolean(l != r))
            }
            (TokenKind::BangEqual, Value::String(l), Value::String(r)) => {
                Ok(Value::Boolean(l != r))
            }

            (TokenKind::EqualEqual, Value::Integer(l), Value::Integer(r)) => {
                Ok(Value::Boolean(l == r))
            }
            (TokenKind::EqualEqual, Value::Boolean(l), Value::Boolean(r)) => {
                Ok(Value::Boolean(l == r))
            }
            (TokenKind::EqualEqual, Value::String(l), Value::String(r)) => {
                Ok(Value::Boolean(l == r))
            }

            (TokenKind::Greater, Value::Integer(l), Value::Integer(r)) => Ok(Value::Boolean(l > r)),
            (TokenKind::Greater, Value::Boolean(l), Value::Boolean(r)) => {
                Ok(Value::Boolean(l && !r))
            }

            (TokenKind::GreaterEqual, Value::Integer(l), Value::Integer(r)) => {
                Ok(Value::Boolean(l >= r))
            }
            (TokenKind::GreaterEqual, Value::Boolean(l), Value::Boolean(r)) => {
                Ok(Value::Boolean(l >= r))
            }

            (TokenKind::Less, Value::Integer(l), Value::Integer(r)) => Ok(Value::Boolean(l < r)),
            (TokenKind::Less, Value::Boolean(l), Value::Boolean(r)) => Ok(Value::Boolean(!l & r)),

            (TokenKind::LessEqual, Value::Integer(l), Value::Integer(r)) => {
                Ok(Value::Boolean(l <= r))
            }
            (TokenKind::LessEqual, Value::Boolean(l), Value::Boolean(r)) => {
                Ok(Value::Boolean(l <= r))
            }

            (op, left, right) => err!(
                ErrorKind::InvalidArguments,
                operator.loc,
                format!("{:?} and {:?} have invalid types for {:?}", left, right, op),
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
                parameter,
                body,
                env: environment,
            } => {
                let old_environment = self.environment.clone();
                let function_environment = EnvBuilder::default().parent(environment).build();

                let parameter_name = parameter
                    .node
                    .get_identifier_name()
                    .ok_or_else(|| Error::new(ErrorKind::InvalidToken, parameter.loc))?;
                let thunk = Value::Thunk {
                    expr: argument,
                    env: self.environment.clone(),
                };
                function_environment.borrow_mut().set(parameter_name, thunk);

                self.environment = function_environment;
                let res = self.evaluate(body)?;
                self.environment = old_environment;

                Ok(res)
            }
            Value::BuiltinFunction { function } => function.call(self.evaluate(argument)?, loc),
            _ => err!(
                ErrorKind::ExpectedExpr,
                loc,
                "Tried to invoke a non-function type",
            ),
        }
    }

    fn evaluate_identifier(&mut self, token: &Located<Token>) -> Result<Value> {
        match &token.node.value {
            TokenValue::Identifier(name) => {
                let value = self.environment.borrow().get(name, &token.loc)?;

                if let Value::BuiltinAction { effect } = value {
                    return effect.call(token.loc.clone());
                }
                self.force(value)
            }
            _ => err!(ErrorKind::UnsupportedExpr, token.loc.clone()),
        }
    }

    fn evaluate_if(
        &mut self,
        branches: Vec<(Located<TypedExpr>, Located<TypedExpr>)>,
        otherwise: Located<TypedExpr>,
    ) -> Result<Value> {
        for (condition, expr) in branches {
            let value = self.evaluate(condition)?;
            if matches!(self.force(value)?, Value::Boolean(true)) {
                return self.evaluate(expr);
            }
        }
        self.evaluate(otherwise)
    }

    fn evaluate_lambda(
        &self,
        parameter: Located<Token>,
        body: Located<TypedExpr>,
    ) -> Result<Value> {
        if TokenKind::Identifier == parameter.node.kind {
            Ok(Value::Function {
                parameter,
                body,
                env: EnvBuilder::default()
                    .parent(self.environment.clone())
                    .build(),
            })
        } else {
            err!(
                ErrorKind::InvalidToken,
                parameter.loc,
                "Expected an identifier"
            )
        }
    }

    fn evaluate_member(
        &mut self,
        receiver: Located<TypedExpr>,
        field: Located<String>,
    ) -> Result<Value> {
        let loc = receiver.loc.clone();
        match *Box::new(self.evaluate(receiver)?) {
            Value::Module { path, exports } => exports.get(&field.node).cloned().ok_or_else(|| {
                Error::with_help(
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
            Value::Thunk {
                expr,
                env: environment,
            } => {
                let old_environment = self.environment.clone();
                self.environment = environment;
                let value = self.evaluate(expr)?;
                self.environment = old_environment;
                self.force(value)
            }
            other => Ok(other),
        }
    }
}
