use crate::alloc::Str;
use std::ffi::c_void;

#[unsafe(no_mangle)]
pub extern "C" fn box_bool(x: bool) -> *mut c_void {
    Box::into_raw(Box::new(x)).cast()
}

#[unsafe(no_mangle)]
pub extern "C" fn box_f64(x: f64) -> *mut c_void {
    Box::into_raw(Box::new(x)).cast()
}

#[unsafe(no_mangle)]
pub extern "C" fn box_i64(x: i64) -> *mut c_void {
    Box::into_raw(Box::new(x)).cast()
}

#[unsafe(no_mangle)]
pub extern "C" fn box_str(x: Str) -> *mut c_void {
    Box::into_raw(Box::new(x)).cast()
}
