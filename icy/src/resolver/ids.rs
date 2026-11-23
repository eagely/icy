use oxc_index::define_index_type;

define_index_type! {
    pub struct SymbolId = u32;
}

define_index_type! {
    pub struct ScopeId = u32;
}
