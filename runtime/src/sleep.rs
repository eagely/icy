use std::time::Duration;

#[unsafe(no_mangle)]
pub extern "C" fn sleep(seconds: i64) {
    std::thread::sleep(Duration::from_secs(
        u64::try_from(seconds).unwrap_or_default(),
    ));
}
