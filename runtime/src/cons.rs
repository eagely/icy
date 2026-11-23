use std::ffi::c_void;

#[repr(C)]
pub struct Cons {
    pub head: *mut c_void,
    pub tail: *mut c_void,
}

#[unsafe(no_mangle)]
pub extern "C" fn cons_alloc(head: *mut c_void, tail: *mut c_void) -> *mut Cons {
    Box::into_raw(Box::new(Cons { head, tail }))
}
