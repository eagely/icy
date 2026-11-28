use crate::model::Type;

#[derive(Clone, Debug)]
pub struct GenericSignature {
    pub params: Vec<Type>,
    pub ret: Type,
}
