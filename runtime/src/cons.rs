use crate::{
    alloc::thunk::{Thunk, thunk_force, thunk_new, thunk_value},
    gc::gc_alloc,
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

    let mut rest = thunk_value(list.cast());
    for _ in 0..start {
        rest = unsafe { (*force_cell(rest)).tail.cast() };
    }
    let mut slice = Take {
        list: rest,
        count: end - start,
    };
    unsafe { take((&raw mut slice).cast()) }.cast()
}

struct Take {
    list: *mut Thunk,
    count: usize,
}

unsafe extern "C" fn take(env: *mut c_void) -> *mut c_void {
    unsafe {
        let Take { list, count } = env.cast::<Take>().read();
        if count == 0 {
            return ptr::null_mut();
        }
        let cell = force_cell(list);
        let rest = gc_alloc(Take {
            list: (*cell).tail.cast(),
            count: count - 1,
        });
        let tail = thunk_new(take as *mut c_void, rest.cast());
        cons_alloc((*cell).head, tail.cast()).cast()
    }
}

fn force_cell(list: *mut Thunk) -> *mut Cons {
    let cell = unsafe { thunk_force(list) }.cast::<Cons>();
    assert!(!cell.is_null(), "list slice out of bounds");
    cell
}
