use crate::{
    cir::CirStmt,
    model::{BinOp, Lit, Located, Pat, Type, UnaryOp},
    resolver::SymbolId,
};

#[derive(Debug, Clone)]
pub struct CirExpr {
    pub kind: CirExprKind,
    pub ty: Type,
}

#[derive(Debug, Clone)]
pub enum CirExprKind {
    Unary {
        op: UnaryOp,
        expr: Box<Located<CirExpr>>,
    },
    Binary {
        left: Box<Located<CirExpr>>,
        op: BinOp,
        right: Box<Located<CirExpr>>,
    },
    Call {
        function: Box<Located<CirExpr>>,
        args: Vec<Located<CirExpr>>,
    },
    Ident(SymbolId),
    Lit(Lit),
    Param(usize),
    LetIn {
        let_sym: SymbolId,
        let_value: Box<Located<CirExpr>>,
        in_body: Box<Located<CirExpr>>,
    },
    ExhaustiveMatch {
        branches: Vec<(Located<CirExpr>, Located<CirExpr>)>,
    },
    If {
        branches: Vec<(Located<CirExpr>, Located<CirExpr>)>,
        otherwise: Box<Located<CirExpr>>,
    },
    Lambda {
        pattern: Located<Pat>,
        body: Box<Located<CirExpr>>,
    },
    List {
        elements: Vec<Located<CirExpr>>,
    },
    StructLit {
        fields: Vec<Located<CirExpr>>,
    },
    Ctor {
        tag: u32,
    },
    Field {
        object: Box<Located<CirExpr>>,
        index: usize,
    },
    Block {
        stmts: Vec<Located<CirStmt>>,
        result: Box<Located<CirExpr>>,
    },
    IsNil(Box<Located<CirExpr>>),
    Head(Box<Located<CirExpr>>),
    Tail(Box<Located<CirExpr>>),
    IsTag {
        expr: Box<Located<CirExpr>>,
        tag: u32,
    },

    // intrinsics
    Cons {
        head: Box<Located<CirExpr>>,
        tail: Box<Located<CirExpr>>,
    },
    Print {
        value: Box<Located<CirExpr>>,
        newline: bool,
    },
    Readln,
    Readfile(Box<Located<CirExpr>>),
    Sleep {
        seconds: Box<Located<CirExpr>>,
    },
    Exit(Box<Located<CirExpr>>),
    Len(Box<Located<CirExpr>>),
    Slice {
        value: Box<Located<CirExpr>>,
        start: Box<Located<CirExpr>>,
        end: Box<Located<CirExpr>>,
    },
    Split {
        value: Box<Located<CirExpr>>,
        delim: Box<Located<CirExpr>>,
    },
    StrToInt(Box<Located<CirExpr>>),
    IntToStr(Box<Located<CirExpr>>),
}

impl CirExpr {
    pub const fn new(kind: CirExprKind, ty: Type) -> Self {
        Self { kind, ty }
    }
}
