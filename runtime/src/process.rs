use std::io::{self, Write as _};

#[unsafe(no_mangle)]
pub extern "C" fn exit_process(code: i64) {
    io::stdout().lock().flush().expect("failed to flush stdout");
    std::process::exit(code as i32);
}
