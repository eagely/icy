pub mod closure;
pub mod primitives;
pub mod str;
pub mod thunk;

pub use closure::Closure;
pub use str::Str;
pub use thunk::Thunk;

#[unsafe(no_mangle)]
pub extern "C" fn struct_alloc(size: u64) -> *mut u8 {
    let words = (size as usize).div_ceil(size_of::<u128>());
    Box::into_raw(Box::<[u128]>::new_uninit_slice(words)).cast::<u8>()
}
