use crate::monomorphizer::MonoType;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ConcreteSignature {
    pub params: Vec<MonoType>,
    pub ret: MonoType,
}
