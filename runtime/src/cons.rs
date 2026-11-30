use crate::alloc::thunk::{Thunk, thunk_force, thunk_value};
use std::{ffi::c_void, ptr};

#[repr(C)]
pub struct Cons {
    pub head: *mut c_void,
    pub tail: *mut c_void,
}

#[unsafe(no_mangle)]
pub extern "C" fn cons_alloc(head: *mut c_void, tail: *mut c_void) -> *mut Cons {
    Box::into_raw(Box::new(Cons { head, tail }))
}

#[unsafe(no_mangle)]
pub extern "C" fn list_len(list: *mut Cons) -> i64 {
    let mut len = 0;
    let mut current = list;
    while !current.is_null() {
        len += 1;
        current = unsafe { thunk_force((*current).tail.cast::<Thunk>()) }.cast();
    }
    len
}

#[unsafe(no_mangle)]
pub extern "C" fn list_slice(list: *mut Cons, start: i64, end: i64) -> *mut Cons {
    let start = usize::try_from(start).expect("list index is negative");
    let end = usize::try_from(end).expect("list index is negative");
    assert!(start <= end, "list slice out of bounds");

    let mut current = list;
    for _ in 0..start {
        assert!(!current.is_null(), "list slice out of bounds");
        current = unsafe { thunk_force((*current).tail.cast::<Thunk>()) }.cast();
    }

    let mut heads = Vec::new();
    for _ in start..end {
        assert!(!current.is_null(), "list slice out of bounds");
        heads.push(unsafe { (*current).head });
        current = unsafe { thunk_force((*current).tail.cast::<Thunk>()) }.cast();
    }

    let mut result: *mut Cons = ptr::null_mut();
    for head in heads.into_iter().rev() {
        let tail = thunk_value(result.cast());
        result = cons_alloc(head, tail.cast());
    }
    result
}
