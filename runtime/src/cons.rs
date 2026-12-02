use crate::{
    alloc::thunk::{Thunk, thunk_force, thunk_value},
    gc::{gc_alloc, gc_alloc_uninit},
};
use std::{ffi::c_void, ptr};

#[repr(C)]
pub struct Cons {
    pub head: *mut c_void,
    pub tail: *mut c_void,
}

#[unsafe(no_mangle)]
pub extern "C" fn cons_alloc(head: *mut c_void, tail: *mut c_void) -> *mut Cons {
    gc_alloc(Cons { head, tail })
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

    let count = end - start;
    let mut cursor = current;
    for _ in 0..count {
        assert!(!cursor.is_null(), "list slice out of bounds");
        cursor = unsafe { thunk_force((*cursor).tail.cast::<Thunk>()) }.cast();
    }

    let heads = gc_alloc_uninit(count * size_of::<*mut c_void>()).cast::<*mut c_void>();
    for i in 0..count {
        unsafe { heads.add(i).write((*current).head) };
        current = unsafe { thunk_force((*current).tail.cast::<Thunk>()) }.cast();
    }

    let mut result: *mut Cons = ptr::null_mut();
    for i in (0..count).rev() {
        let tail = thunk_value(result.cast());
        result = cons_alloc(unsafe { *heads.add(i) }, tail.cast());
    }
    result
}
