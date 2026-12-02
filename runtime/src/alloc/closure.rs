use crate::gc::gc_alloc;
use std::ffi::c_void;

#[repr(C)]
pub struct Closure {
    pub func: *mut c_void,
    pub env: *mut c_void,
}

#[unsafe(no_mangle)]
pub extern "C" fn box_closure(closure: Closure) -> *mut c_void {
    gc_alloc(closure).cast()
}
