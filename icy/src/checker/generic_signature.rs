use crate::model::Ty;

#[derive(Clone, Debug)]
pub struct GenericSignature {
    pub params: Vec<Ty>,
    pub ret: Ty,
}
