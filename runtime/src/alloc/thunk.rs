use crate::gc::gc_alloc;
use std::{ffi::c_void, io::Write as _, mem, ptr};

/// A memoized computation.
#[repr(C)]
pub struct Thunk {
    func: *mut c_void,
    env: *mut c_void,
    state: u8,
    value: *mut c_void,
}

const UNEVALUATED: u8 = 0;
const EVALUATING: u8 = 1;
const EVALUATED: u8 = 2;

type ThunkFn = unsafe extern "C" fn(*mut c_void) -> *mut c_void;

#[unsafe(no_mangle)]
pub extern "C" fn thunk_new(func: *mut c_void, env: *mut c_void) -> *mut Thunk {
    gc_alloc(Thunk {
        func,
        env,
        state: UNEVALUATED,
        value: ptr::null_mut(),
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn thunk_value(value: *mut c_void) -> *mut Thunk {
    gc_alloc(Thunk {
        func: ptr::null_mut(),
        env: ptr::null_mut(),
        state: EVALUATED,
        value,
    })
}

/// Evaluates a thunk on first use and caches the result.
///
/// # Safety
///
/// `thunk` must be a valid pointer (returned by `thunk_new` or `thunk_value`).
/// The function stored in an unevaluated thunk must be a valid `ThunkFn`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn thunk_force(thunk: *mut Thunk) -> *mut c_void {
    unsafe {
        match (*thunk).state {
            EVALUATED => (*thunk).value,
            UNEVALUATED => {
                (*thunk).state = EVALUATING;
                let func: ThunkFn = mem::transmute((*thunk).func);
                let value = func(mem::take(&mut (*thunk).env));
                (*thunk).value = value;
                (*thunk).state = EVALUATED;
                value
            }
            _ => {
                let _ = std::io::stdout().flush();
                eprintln!("<<loop>> (thunk forced while it is being evaluated)");
                std::process::exit(1);
            }
        }
    }
}
