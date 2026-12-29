use crate::{alloc::Str, process::fail};
use std::io::{self, Write as _};

fn write(s: &str) {
    let mut stdout = io::stdout().lock();
    stdout
        .write_all(s.as_bytes())
        .unwrap_or_else(|e| fail(format!("could not write to stdout: {e}")));
}

#[unsafe(no_mangle)]
pub extern "C" fn print_str(s: Str) {
    write(unsafe { s.as_rust_str() });
}

#[unsafe(no_mangle)]
pub extern "C" fn print_i64(value: i64) {
    write(&value.to_string());
}

#[unsafe(no_mangle)]
pub extern "C" fn print_f64(value: f64) {
    write(&value.to_string());
}

#[unsafe(no_mangle)]
pub extern "C" fn print_bool(value: bool) {
    write(if value { "true" } else { "false" });
}

#[unsafe(no_mangle)]
pub extern "C" fn print_unit() {
    write("()");
}

#[unsafe(no_mangle)]
pub extern "C" fn print_newline() {
    write("\n");
}

#[unsafe(no_mangle)]
pub extern "C" fn print_flush() {
    io::stdout()
        .flush()
        .unwrap_or_else(|e| fail(format!("could not write to stdout: {e}")));
}
