use crate::{
    checker::{GenericSignature, Scheme},
    cir::{CirExpr, CirExprKind},
    model::{Loc, Located, LocatedExt as _, Ty, TyVar},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Intrinsic {
    Cons,
    Print,
    Println,
}

pub struct IntrinsicDefinition {
    pub signature: GenericSignature,
    pub body: Located<CirExpr>,
}

impl Intrinsic {
    pub const ALL: &'static [Self] = &[Self::Cons, Self::Print, Self::Println];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Cons => "cons",
            Self::Print => "print",
            Self::Println => "println",
        }
    }

    pub fn scheme(self) -> Scheme {
        let (signature, vars) = self.signature();
        let ty = signature
            .params
            .iter()
            .rev()
            .fold(signature.ret, |ret, param| Ty::Arrow {
                param: Box::new(param.clone()),
                ret: Box::new(ret),
            });

        Scheme {
            vars,
            constraints: Vec::new(),
            ty,
        }
    }

    pub fn definition(self, loc: Loc) -> IntrinsicDefinition {
        let (signature, _) = self.signature();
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
                    Ty::Unit,
                )
                .at(loc)
            }
        };

        IntrinsicDefinition { signature, body }
    }

    fn signature(self) -> (GenericSignature, Vec<TyVar>) {
        match self {
            Self::Cons => {
                let element = TyVar::fresh();
                let element_ty = Ty::Var(element.clone());
                let list = Ty::List {
                    elements: Box::new(element_ty.clone()),
                };
                let signature = GenericSignature {
                    params: vec![element_ty, list.clone()],
                    ret: list,
                };
                (signature, vec![element])
            }
            Self::Print | Self::Println => {
                let value = TyVar::fresh();
                let signature = GenericSignature {
                    params: vec![Ty::Var(value.clone())],
                    ret: Ty::Unit,
                };
                (signature, vec![value])
            }
        }
    }
}
