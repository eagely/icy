use crate::print::print_flush;
use std::{
    fmt,
    io::{self, Write as _},
    process,
};

pub(crate) fn fail(message: impl fmt::Display) -> ! {
    let _ = io::stdout().flush();
    eprintln!("Runtime error: {message}");
    process::exit(1);
}

#[unsafe(no_mangle)]
pub extern "C" fn exit_process(code: i64) {
    print_flush();
    process::exit(code as i32);
}
