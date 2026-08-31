use crate::model::{Lit, Located, Pat, Ty, UnaryOp, ops::BinOp};

#[derive(Clone, Debug)]
pub struct TypedExpr {
    pub kind: TypedExprKind,
    pub ty: Ty,
}

#[derive(Clone, Debug)]
pub enum TypedExprKind {
    Unary {
        op: Located<UnaryOp>,
        expr: Box<Located<TypedExpr>>,
    },
    Binary {
        left: Box<Located<TypedExpr>>,
        op: Located<BinOp>,
        right: Box<Located<TypedExpr>>,
    },
    Call {
        function: Box<Located<TypedExpr>>,
        arg: Box<Located<TypedExpr>>,
    },
    Ident {
        name: Located<String>,
    },
    If {
        branches: Vec<(Located<TypedExpr>, Located<TypedExpr>)>,
        otherwise: Box<Located<TypedExpr>>,
    },
    Lambda {
        pattern: Located<Pat>,
        body: Box<Located<TypedExpr>>,
    },
    Lit {
        value: Located<Lit>,
    },
    List {
        elements: Vec<Located<TypedExpr>>,
    },
    Member {
        receiver: Box<Located<TypedExpr>>,
        field: Located<String>,
    },
}
