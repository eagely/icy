use super::{Located, Token};
use crate::model::{Pat, Ty};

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
    Ident {
        token: Located<Token>,
    },
    If {
        branches: Vec<(Located<TypedExpr>, Located<TypedExpr>)>,
        otherwise: Box<Located<TypedExpr>>,
    },
    Lambda {
        pattern: Located<Pat>,
        body: Box<Located<TypedExpr>>,
    },
    Literal {
        token: Located<Token>,
    },
    List {
        elements: Vec<Located<TypedExpr>>,
    },
    Member {
        receiver: Box<Located<TypedExpr>>,
        field: Located<String>,
    },
}
