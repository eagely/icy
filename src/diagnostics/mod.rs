pub type Result<T> = std::result::Result<T, Error>;

pub mod error;
pub mod warning;

pub use error::Error;
pub use error::ErrorKind;
pub use warning::Warning;
pub use warning::WarningKind;
