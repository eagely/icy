use super::{Located, Token};
use crate::model::Ty;

#[derive(Clone, Debug)]
pub struct TypedExpr {
    pub kind: TypedExprKind,
    pub ty: Ty,
}

#[derive(Clone, Debug)]
pub enum TypedExprKind {
    Unary {
        op: Located<Token>,
        expr: Box<Located<TypedExpr>>,
    },
    Binary {
        left: Box<Located<TypedExpr>>,
        op: Located<Token>,
        right: Box<Located<TypedExpr>>,
    },
    Call {
        function: Box<Located<TypedExpr>>,
        arg: Box<Located<TypedExpr>>,
    },
    Identifier {
        token: Located<Token>,
    },
    If {
        branches: Vec<(Located<TypedExpr>, Located<TypedExpr>)>,
        otherwise: Box<Located<TypedExpr>>,
    },
    Lambda {
        param: Located<Token>,
        body: Box<Located<TypedExpr>>,
    },
    Literal {
        token: Located<Token>,
    },
    Member {
        receiver: Box<Located<TypedExpr>>,
        field: Located<String>,
    },
}
