use crate::{
    alloc::{primitives::box_str, thunk::thunk_value},
    cons::{Cons, cons_alloc},
    gc::{gc_alloc_atomic, gc_alloc_uninit},
};
use std::{io::stdin, ptr, slice, str::from_utf8};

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

fn str_from_bytes(bytes: Vec<u8>) -> Str {
    let len = bytes.len() as u64;
    let data = gc_alloc_atomic(bytes.len());
    unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len()) };
    Str { len, data }
}

#[unsafe(no_mangle)]
pub extern "C" fn str_concat(a: Str, b: Str) -> Str {
    let a_s = unsafe { a.as_rust_str() };
    let b_s = unsafe { b.as_rust_str() };

    str_from_bytes(format!("{a_s}{b_s}").into_bytes())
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

    let count = if delim.is_empty() {
        text.chars().count()
    } else {
        text.split(delim).count()
    };
    let pieces = gc_alloc_uninit(count * size_of::<Str>()).cast::<Str>();
    if delim.is_empty() {
        for (i, (offset, c)) in text.char_indices().enumerate() {
            unsafe {
                pieces.add(i).write(Str {
                    len: c.len_utf8() as u64,
                    data: text[offset..].as_ptr(),
                });
            }
        }
    } else {
        for (i, piece) in text.split(delim).enumerate() {
            unsafe {
                pieces.add(i).write(Str {
                    len: piece.len() as u64,
                    data: piece.as_ptr(),
                });
            }
        }
    }

    let mut list: *mut Cons = ptr::null_mut();
    for i in (0..count).rev() {
        let head = thunk_value(box_str(unsafe { ptr::read(pieces.add(i)) }));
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
    str_from_bytes(n.to_string().into_bytes())
}

#[unsafe(no_mangle)]
pub extern "C" fn readln() -> Str {
    let mut line = String::new();
    let _ = stdin().read_line(&mut line);

    while line.ends_with('\n') || line.ends_with('\r') {
        line.pop();
    }

    str_from_bytes(line.into_bytes())
}

#[unsafe(no_mangle)]
pub extern "C" fn readfile(path: Str) -> Str {
    let path = unsafe { path.as_rust_str() };
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("could not read file `{path}`: {e}"));
    let text = String::from_utf8(bytes)
        .unwrap_or_else(|e| panic!("file `{path}` is not valid UTF-8: {e}"));

    str_from_bytes(text.into_bytes())
}
