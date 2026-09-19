#[derive(Clone, Debug, PartialEq)]
pub enum Lit {
    Bool(bool),
    Float(f64),
    Int(i64),
    Str(String),
    Unit,
}
