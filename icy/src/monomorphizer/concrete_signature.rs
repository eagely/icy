use crate::monomorphizer::MonoTy;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ConcreteSignature {
    pub params: Vec<MonoTy>,
    pub ret: MonoTy,
}
