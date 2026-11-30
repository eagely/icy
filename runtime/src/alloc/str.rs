use crate::{
    alloc::thunk::thunk_value,
    cons::{Cons, cons_alloc},
};
use std::{io::stdin, mem::forget, ptr, slice, str::from_utf8};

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
pub extern "C" fn str_slice(s: Str, start: i64, end: i64) -> Str {
    let len = usize::try_from(s.len).expect("string length exceeds address space");
    let start = usize::try_from(start).expect("string index is negative");
    let end = usize::try_from(end).expect("string index is negative");
    assert!(start <= end && end <= len, "string slice out of bounds");

    let bytes = unsafe { slice::from_raw_parts(s.data, len) };
    assert!(
        is_char_boundary(bytes, start) && is_char_boundary(bytes, end),
        "string slice is not on UTF-8 boundaries"
    );

    Str {
        len: (end - start) as u64,
        data: unsafe { s.data.add(start) },
    }
}

fn is_char_boundary(bytes: &[u8], index: usize) -> bool {
    index == bytes.len() || (bytes[index] & 0b1100_0000) != 0b1000_0000
}

#[unsafe(no_mangle)]
pub extern "C" fn str_split(s: Str, delim: Str) -> *mut Cons {
    let delim = unsafe { delim.as_rust_str() };
    let text = unsafe { s.as_rust_str() };

    let pieces: Vec<Str> = if delim.is_empty() {
        text.char_indices()
            .map(|(i, c)| Str {
                len: c.len_utf8() as u64,
                data: text[i..].as_ptr(),
            })
            .collect()
    } else {
        text.split(delim)
            .map(|piece| Str {
                len: piece.len() as u64,
                data: piece.as_ptr(),
            })
            .collect()
    };

    let mut list: *mut Cons = ptr::null_mut();
    for piece in pieces.into_iter().rev() {
        let head = thunk_value(Box::into_raw(Box::new(piece)).cast());
        let tail = thunk_value(list.cast());
        list = cons_alloc(head.cast(), tail.cast());
    }
    list
}

#[unsafe(no_mangle)]
pub extern "C" fn str_to_int(s: Str) -> i64 {
    let s = unsafe { s.as_rust_str() };
    s.parse()
        .unwrap_or_else(|e| panic!("could not parse `{s}` as Int: {e}"))
}

#[unsafe(no_mangle)]
pub extern "C" fn int_to_str(n: i64) -> Str {
    let mut vec = n.to_string().into_bytes();
    let ptr = vec.as_mut_ptr();
    let len = vec.len() as u64;
    forget(vec);

    Str { len, data: ptr }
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

#[unsafe(no_mangle)]
pub extern "C" fn readfile(path: Str) -> Str {
    let path = unsafe { path.as_rust_str() };
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("could not read file `{path}`: {e}"));
    let text = String::from_utf8(bytes)
        .unwrap_or_else(|e| panic!("file `{path}` is not valid UTF-8: {e}"));

    let mut vec = text.into_bytes();
    let ptr = vec.as_mut_ptr();
    let len = vec.len() as u64;
    forget(vec);

    Str { len, data: ptr }
}
