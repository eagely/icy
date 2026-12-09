use crate::{
    model::{BinOp, Lit, Located, Pat, UnaryOp},
    monomorphizer::{MonoStmt, MonoType},
    resolver::SymbolId,
};

#[derive(Clone, Debug)]
pub struct MonoExpr {
    pub kind: MonoExprKind,
    pub ty: MonoType,
}

/// A specialized instance of a generic function.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Instance {
    pub sym: SymbolId,
    pub args: Vec<MonoType>,
    pub ret: MonoType,
}

/// Identifies a compiled local function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LocalKey {
    pub sym: SymbolId,
    /// The instance of the enclosing scope.
    ///
    /// There is a unique instance for each specialized type of the enclosing scope.
    pub scope_instance: u32,
    /// The specialized type of the local function itself.
    pub specialization: u32,
}

#[derive(Clone, Debug)]
pub enum MonoExprKind {
    Unary {
        op: UnaryOp,
        expr: Box<Located<MonoExpr>>,
    },
    Binary {
        left: Box<Located<MonoExpr>>,
        op: BinOp,
        right: Box<Located<MonoExpr>>,
    },
    Call {
        function: Box<Located<MonoExpr>>,
        args: Vec<Located<MonoExpr>>,
    },
    Ident(SymbolId),
    Instance(Instance),
    LocalRef(LocalKey),
    Lit(Lit),
    Param(usize),
    LetIn {
        let_sym: SymbolId,
        let_value: Box<Located<MonoExpr>>,
        in_body: Box<Located<MonoExpr>>,
    },
    ExhaustiveMatch {
        branches: Vec<(Located<MonoExpr>, Located<MonoExpr>)>,
    },
    If {
        branches: Vec<(Located<MonoExpr>, Located<MonoExpr>)>,
        otherwise: Box<Located<MonoExpr>>,
    },
    Lambda {
        pattern: Located<Pat>,
        body: Box<Located<MonoExpr>>,
    },
    List {
        elements: Vec<Located<MonoExpr>>,
    },
    StructLit {
        fields: Vec<Located<MonoExpr>>,
    },
    Ctor {
        tag: u32,
    },
    Field {
        object: Box<Located<MonoExpr>>,
        index: usize,
    },
    Block {
        stmts: Vec<Located<MonoStmt>>,
        result: Box<Located<MonoExpr>>,
    },
    IsNil(Box<Located<MonoExpr>>),
    Head(Box<Located<MonoExpr>>),
    Tail(Box<Located<MonoExpr>>),
    IsTag {
        expr: Box<Located<MonoExpr>>,
        tag: u32,
    },

    // intrinsics
    Cons {
        head: Box<Located<MonoExpr>>,
        tail: Box<Located<MonoExpr>>,
    },
    Print {
        value: Box<Located<MonoExpr>>,
        newline: bool,
    },
    Readln,
    Readfile(Box<Located<MonoExpr>>),
    Sleep {
        seconds: Box<Located<MonoExpr>>,
    },
    Exit(Box<Located<MonoExpr>>),
    Len(Box<Located<MonoExpr>>),
    Slice {
        value: Box<Located<MonoExpr>>,
        start: Box<Located<MonoExpr>>,
        end: Box<Located<MonoExpr>>,
    },
    Split {
        value: Box<Located<MonoExpr>>,
        delim: Box<Located<MonoExpr>>,
    },
    StrToInt(Box<Located<MonoExpr>>),
    IntToStr(Box<Located<MonoExpr>>),
}
