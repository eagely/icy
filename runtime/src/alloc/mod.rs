pub mod closure;
pub mod primitives;
pub mod str;
pub mod thunk;

pub use closure::Closure;
pub use str::Str;
pub use thunk::Thunk;

use crate::gc::gc_alloc_uninit;

#[unsafe(no_mangle)]
pub extern "C" fn alloc_uninit(size: u64) -> *mut u8 {
    gc_alloc_uninit(size as usize)
}
