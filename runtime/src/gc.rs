use std::ffi::c_void;

unsafe extern "C" {
    fn GC_init();
    fn GC_malloc(size: usize) -> *mut c_void;
    fn GC_malloc_atomic(size: usize) -> *mut c_void;
    fn GC_set_all_interior_pointers(enable: i32);
}

#[unsafe(no_mangle)]
pub extern "C" fn gc_init() {
    unsafe {
        GC_set_all_interior_pointers(1);
        GC_init();
    }
}

pub(crate) fn gc_alloc<T>(value: T) -> *mut T {
    unsafe {
        let ptr = GC_malloc(size_of::<T>()).cast::<T>();
        ptr.write(value);
        ptr
    }
}

pub(crate) fn gc_alloc_uninit(size: usize) -> *mut u8 {
    unsafe { GC_malloc(size.max(1)).cast() }
}

pub(crate) fn gc_alloc_atomic(size: usize) -> *mut u8 {
    unsafe { GC_malloc_atomic(size.max(1)).cast() }
}
