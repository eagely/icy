use std::{io::Write as _, slice};

#[repr(C)]
pub struct Str {
    pub len: u64,
    pub data: *const u8,
}

impl Str {
    unsafe fn as_rust_str(&self) -> &str {
        let bytes = unsafe {
            slice::from_raw_parts(
                self.data,
                usize::try_from(self.len).expect("string length exceeds address space"),
            )
        };
        std::str::from_utf8(bytes).unwrap()
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn println(s: Str) {
    println!("{}", unsafe { s.as_rust_str() });
}

#[unsafe(no_mangle)]
pub extern "C" fn print(s: Str) {
    let mut stdout = std::io::stdout().lock();
    stdout
        .write_all(unsafe { s.as_rust_str() }.as_bytes())
        .expect("failed to write to stdout");
    stdout.flush().expect("failed to flush stdout");
}

#[unsafe(no_mangle)]
pub extern "C" fn str_concat(a: Str, b: Str) -> Str {
    let a_s = unsafe { a.as_rust_str() };
    let b_s = unsafe { b.as_rust_str() };

    let combined = format!("{a_s}{b_s}");

    let mut vec = combined.into_bytes();
    let ptr = vec.as_mut_ptr();
    let len = vec.len() as u64;
    std::mem::forget(vec);

    Str { len, data: ptr }
}

#[unsafe(no_mangle)]
pub extern "C" fn str_eq(a: Str, b: Str) -> bool {
    let a_s = unsafe { a.as_rust_str() };
    let b_s = unsafe { b.as_rust_str() };
    a_s == b_s
}
