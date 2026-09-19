use std::ffi::c_void;

#[repr(C)]
pub struct Cons {
    pub head: *mut c_void,
    pub tail: *mut Self,
}

#[unsafe(no_mangle)]
pub extern "C" fn cons_alloc(head: *mut c_void, tail: *mut Cons) -> *mut Cons {
    Box::into_raw(Box::new(Cons { head, tail }))
}

#[unsafe(no_mangle)]
pub const extern "C" fn list_is_empty(list: *mut Cons) -> bool {
    list.is_null()
}

/// Returns the head of a cons cell.
///
/// # Safety
///
/// `list` must be a valid, properly aligned pointer to an initialized
/// `Cons`. It must not be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn list_head(list: *mut Cons) -> *mut c_void {
    unsafe { (*list).head }
}

/// Returns the tail of a cons cell.
///
/// # Safety
///
/// `list` must be a valid, properly aligned pointer to an initialized
/// `Cons`. It must not be null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn list_tail(list: *mut Cons) -> *mut Cons {
    unsafe { (*list).tail }
}
