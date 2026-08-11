#[derive(Clone, Debug, PartialEq)]
pub enum Lit {
    Bool(bool),
    Float(f64),
    Int(i128),
    Str(String),
}
