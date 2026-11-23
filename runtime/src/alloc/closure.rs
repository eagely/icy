use std::ffi::c_void;

#[repr(C)]
pub struct Closure {
    pub func: *mut c_void,
    pub env: *mut c_void,
}

#[unsafe(no_mangle)]
pub extern "C" fn box_closure(closure: Closure) -> *mut c_void {
    Box::into_raw(Box::new(closure)).cast()
}

#[unsafe(no_mangle)]
pub extern "C" fn env_alloc(size: u64) -> *mut u8 {
    let words = (size as usize).div_ceil(size_of::<u128>());
    Box::into_raw(Box::<[u128]>::new_uninit_slice(words)).cast::<u8>()
}
