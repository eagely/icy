use std::{io::stdin, mem::forget, slice, str::from_utf8};

#[repr(C)]
pub struct Str {
    pub len: u64,
    pub data: *const u8,
}

impl Str {
    pub(crate) unsafe fn as_rust_str(&self) -> &str {
        let bytes = unsafe {
            slice::from_raw_parts(
                self.data,
                usize::try_from(self.len).expect("string length exceeds address space"),
            )
        };
        from_utf8(bytes).unwrap()
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn str_concat(a: Str, b: Str) -> Str {
    let a_s = unsafe { a.as_rust_str() };
    let b_s = unsafe { b.as_rust_str() };

    let combined = format!("{a_s}{b_s}");

    let mut vec = combined.into_bytes();
    let ptr = vec.as_mut_ptr();
    let len = vec.len() as u64;
    forget(vec);

    Str { len, data: ptr }
}

#[unsafe(no_mangle)]
pub extern "C" fn str_eq(a: Str, b: Str) -> bool {
    let a_s = unsafe { a.as_rust_str() };
    let b_s = unsafe { b.as_rust_str() };
    a_s == b_s
}

#[unsafe(no_mangle)]
pub extern "C" fn readln() -> Str {
    let mut line = String::new();
    let _ = stdin().read_line(&mut line);

    while line.ends_with('\n') || line.ends_with('\r') {
        line.pop();
    }

    let mut vec = line.into_bytes();
    let ptr = vec.as_mut_ptr();
    let len = vec.len() as u64;
    forget(vec);

    Str { len, data: ptr }
}
