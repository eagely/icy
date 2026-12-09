use crate::{
    checker::{Constraint, GenericSignature, Scheme},
    cir::{CirExpr, CirExprKind, CirStmt},
    model::{Lit, Loc, Located, LocatedExt as _, Type, TypeVar},
};

/// An intrinsic is a function that cannot be defined in standard Icy source
/// and is therefore defined using a custom CIR node and special treatment in codegen.
///
/// Usually this is because of memory management or some other external stuff.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Intrinsic {
    Cons,
    Print,
    Println,
    Readln,
    Readfile,
    Sleep,
    Exit,
    Len,
    Slice,
    Split,
    StrToInt,
    IntToStr,
    Assert,
}

pub struct IntrinsicDefinition {
    pub signature: GenericSignature,
    pub body: Located<CirExpr>,
}

impl Intrinsic {
    pub const ALL: &'static [Self] = &[
        Self::Cons,
        Self::Print,
        Self::Println,
        Self::Readln,
        Self::Readfile,
        Self::Sleep,
        Self::Exit,
        Self::Len,
        Self::Slice,
        Self::Split,
        Self::StrToInt,
        Self::IntToStr,
        Self::Assert,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Cons => "cons",
            Self::Print => "print",
            Self::Println => "println",
            Self::Readln => "readln",
            Self::Readfile => "readfile",
            Self::Sleep => "sleep",
            Self::Exit => "exit",
            Self::Len => "len",
            Self::Slice => "slice",
            Self::Split => "split",
            Self::StrToInt => "str_to_int",
            Self::IntToStr => "int_to_str",
            Self::Assert => "assert",
        }
    }

    /// Scheme for the checker.
    pub fn scheme(self) -> Scheme {
        let (vars, ty) = match self {
            Self::Cons => {
                let element = TypeVar::fresh();
                let element_type = Type::Var(element.clone());
                let list = Type::List {
                    elements: Box::new(element_type.clone()),
                };
                let ty = Type::Arrow {
                    param: Box::new(element_type),
                    ret: Box::new(Type::Arrow {
                        param: Box::new(list.clone()),
                        ret: Box::new(list),
                    }),
                };
                (vec![element], ty)
            }
            Self::Print | Self::Println => {
                let value = TypeVar::fresh();
                let ty = Type::Arrow {
                    param: Box::new(Type::Var(value.clone())),
                    ret: Box::new(Type::Action {
                        ret: Box::new(Type::Unit),
                    }),
                };
                (vec![value], ty)
            }
            Self::Readln => (
                vec![],
                Type::Action {
                    ret: Box::new(Type::Str),
                },
            ),
            Self::Readfile => (
                vec![],
                Type::Arrow {
                    param: Box::new(Type::Str),
                    ret: Box::new(Type::Action {
                        ret: Box::new(Type::Str),
                    }),
                },
            ),
            Self::Sleep => (
                vec![],
                Type::Arrow {
                    param: Box::new(Type::Int),
                    ret: Box::new(Type::Action {
                        ret: Box::new(Type::Unit),
                    }),
                },
            ),
            Self::Exit => (
                vec![],
                Type::Arrow {
                    param: Box::new(Type::Int),
                    ret: Box::new(Type::Action {
                        ret: Box::new(Type::Unit),
                    }),
                },
            ),
            Self::Len => {
                let element = TypeVar::fresh();
                let ty = Type::Arrow {
                    param: Box::new(Type::Var(element.clone())),
                    ret: Box::new(Type::Int),
                };
                (vec![element], ty)
            }
            Self::Slice => {
                let element = TypeVar::fresh();
                let element_type = Type::Var(element.clone());
                let ty = Type::Arrow {
                    param: Box::new(element_type.clone()),
                    ret: Box::new(Type::Arrow {
                        param: Box::new(Type::Int),
                        ret: Box::new(Type::Arrow {
                            param: Box::new(Type::Int),
                            ret: Box::new(element_type),
                        }),
                    }),
                };
                (vec![element], ty)
            }
            Self::Split => (
                vec![],
                Type::Arrow {
                    param: Box::new(Type::Str),
                    ret: Box::new(Type::Arrow {
                        param: Box::new(Type::Str),
                        ret: Box::new(Type::List {
                            elements: Box::new(Type::Str),
                        }),
                    }),
                },
            ),
            Self::StrToInt => (
                vec![],
                Type::Arrow {
                    param: Box::new(Type::Str),
                    ret: Box::new(Type::Int),
                },
            ),
            Self::IntToStr => (
                vec![],
                Type::Arrow {
                    param: Box::new(Type::Int),
                    ret: Box::new(Type::Str),
                },
            ),
            Self::Assert => (
                vec![],
                Type::Arrow {
                    param: Box::new(Type::Bool),
                    ret: Box::new(Type::Action {
                        ret: Box::new(Type::Unit),
                    }),
                },
            ),
        };

        let constraints = match self {
            Self::Len | Self::Slice => vec![Constraint::Sized(vars[0].clone()).at(Loc::zero())],
            _ => Vec::new(),
        };

        Scheme {
            vars,
            constraints,
            ty,
        }
    }

    /// CIR definition of the intrinsic
    pub fn definition(self, loc: Loc) -> IntrinsicDefinition {
        let signature = self.signature();
        let body = match self {
            Self::Cons => {
                let head = CirExpr::new(CirExprKind::Param(0), signature.params[0].clone()).at(loc);
                let tail = CirExpr::new(CirExprKind::Param(1), signature.params[1].clone()).at(loc);
                CirExpr::new(
                    CirExprKind::Cons {
                        head: Box::new(head),
                        tail: Box::new(tail),
                    },
                    signature.ret.clone(),
                )
                .at(loc)
            }
            Self::Print | Self::Println => {
                let value =
                    CirExpr::new(CirExprKind::Param(0), signature.params[0].clone()).at(loc);
                CirExpr::new(
                    CirExprKind::Print {
                        value: Box::new(value),
                        newline: matches!(self, Self::Println),
                    },
                    signature.ret.clone(),
                )
                .at(loc)
            }
            Self::Readln => CirExpr::new(CirExprKind::Readln, signature.ret.clone()).at(loc),
            Self::Readfile => {
                let path = CirExpr::new(CirExprKind::Param(0), signature.params[0].clone()).at(loc);
                CirExpr::new(CirExprKind::Readfile(Box::new(path)), signature.ret.clone()).at(loc)
            }
            Self::Sleep => {
                let seconds =
                    CirExpr::new(CirExprKind::Param(0), signature.params[0].clone()).at(loc);
                CirExpr::new(
                    CirExprKind::Sleep {
                        seconds: Box::new(seconds),
                    },
                    signature.ret.clone(),
                )
                .at(loc)
            }
            Self::Exit => {
                let code = CirExpr::new(CirExprKind::Param(0), signature.params[0].clone()).at(loc);
                CirExpr::new(CirExprKind::Exit(Box::new(code)), signature.ret.clone()).at(loc)
            }
            Self::Len => {
                let value =
                    CirExpr::new(CirExprKind::Param(0), signature.params[0].clone()).at(loc);
                CirExpr::new(CirExprKind::Len(Box::new(value)), signature.ret.clone()).at(loc)
            }
            Self::Slice => {
                let value =
                    CirExpr::new(CirExprKind::Param(0), signature.params[0].clone()).at(loc);
                let start =
                    CirExpr::new(CirExprKind::Param(1), signature.params[1].clone()).at(loc);
                let end = CirExpr::new(CirExprKind::Param(2), signature.params[2].clone()).at(loc);
                CirExpr::new(
                    CirExprKind::Slice {
                        value: Box::new(value),
                        start: Box::new(start),
                        end: Box::new(end),
                    },
                    signature.ret.clone(),
                )
                .at(loc)
            }
            Self::Split => {
                let value =
                    CirExpr::new(CirExprKind::Param(0), signature.params[0].clone()).at(loc);
                let delim =
                    CirExpr::new(CirExprKind::Param(1), signature.params[1].clone()).at(loc);
                CirExpr::new(
                    CirExprKind::Split {
                        value: Box::new(value),
                        delim: Box::new(delim),
                    },
                    signature.ret.clone(),
                )
                .at(loc)
            }
            Self::StrToInt => {
                let value =
                    CirExpr::new(CirExprKind::Param(0), signature.params[0].clone()).at(loc);
                CirExpr::new(
                    CirExprKind::StrToInt(Box::new(value)),
                    signature.ret.clone(),
                )
                .at(loc)
            }
            Self::IntToStr => {
                let value =
                    CirExpr::new(CirExprKind::Param(0), signature.params[0].clone()).at(loc);
                CirExpr::new(
                    CirExprKind::IntToStr(Box::new(value)),
                    signature.ret.clone(),
                )
                .at(loc)
            }
            Self::Assert => {
                let condition =
                    CirExpr::new(CirExprKind::Param(0), signature.params[0].clone()).at(loc);
                let message = CirExpr::new(
                    CirExprKind::Lit(Lit::Str("assertion failed".to_string())),
                    Type::Str,
                )
                .at(loc);
                assert_failure(condition, message, signature.ret.clone(), loc)
            }
        };

        IntrinsicDefinition { signature, body }
    }

    /// Plain signature without `Action`.
    fn signature(self) -> GenericSignature {
        match self {
            Self::Cons => {
                let element = TypeVar::fresh();
                let element_type = Type::Var(element);
                let list = Type::List {
                    elements: Box::new(element_type.clone()),
                };
                GenericSignature {
                    params: vec![element_type, list.clone()],
                    ret: list,
                }
            }
            Self::Print | Self::Println => {
                let value = TypeVar::fresh();
                GenericSignature {
                    params: vec![Type::Var(value)],
                    ret: Type::Unit,
                }
            }
            Self::Readln => GenericSignature {
                params: vec![],
                ret: Type::Str,
            },
            Self::Readfile => GenericSignature {
                params: vec![Type::Str],
                ret: Type::Str,
            },
            Self::Sleep => GenericSignature {
                params: vec![Type::Int],
                ret: Type::Unit,
            },
            Self::Exit => GenericSignature {
                params: vec![Type::Int],
                ret: Type::Unit,
            },
            Self::Len => {
                let element = TypeVar::fresh();
                GenericSignature {
                    params: vec![Type::Var(element)],
                    ret: Type::Int,
                }
            }
            Self::Slice => {
                let element = TypeVar::fresh();
                GenericSignature {
                    params: vec![Type::Var(element.clone()), Type::Int, Type::Int],
                    ret: Type::Var(element),
                }
            }
            Self::Split => GenericSignature {
                params: vec![Type::Str, Type::Str],
                ret: Type::List {
                    elements: Box::new(Type::Str),
                },
            },
            Self::StrToInt => GenericSignature {
                params: vec![Type::Str],
                ret: Type::Int,
            },
            Self::IntToStr => GenericSignature {
                params: vec![Type::Int],
                ret: Type::Str,
            },
            Self::Assert => GenericSignature {
                params: vec![Type::Bool],
                ret: Type::Unit,
            },
        }
    }
}

fn assert_failure(
    condition: Located<CirExpr>,
    message: Located<CirExpr>,
    ret: Type,
    loc: Loc,
) -> Located<CirExpr> {
    let success = CirExpr::new(CirExprKind::Lit(Lit::Unit), ret.clone()).at(loc);
    let print = CirExpr::new(
        CirExprKind::Print {
            value: Box::new(message),
            newline: true,
        },
        ret.clone(),
    )
    .at(loc);
    let exit = CirExpr::new(
        CirExprKind::Exit(Box::new(
            CirExpr::new(CirExprKind::Lit(Lit::Int(1)), Type::Int).at(loc),
        )),
        ret.clone(),
    )
    .at(loc);
    let fail = CirExpr::new(
        CirExprKind::Block {
            stmts: vec![CirStmt::Expr(print.node).at(loc)],
            result: Box::new(exit),
        },
        ret.clone(),
    )
    .at(loc);

    CirExpr::new(
        CirExprKind::If {
            branches: vec![(condition, success)],
            otherwise: Box::new(fail),
        },
        ret,
    )
    .at(loc)
}
