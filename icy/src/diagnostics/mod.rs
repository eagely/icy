pub mod error;
pub mod warning;

pub use error::{Error, ErrorKind};
pub use warning::{Warning, WarningKind};

use crate::{ice, model::Loc};
use std::fmt::Display;

pub type Result<T> = std::result::Result<T, Error>;

pub trait UnwrapOrIce<T> {
    fn unwrap_or_ice(self, loc: Loc, msg: impl Display) -> T;
    fn unwrap_or_ice_with<D: Display>(self, loc: Loc, msg: impl FnOnce() -> D) -> T;
}

impl<T> UnwrapOrIce<T> for Option<T> {
    fn unwrap_or_ice(self, loc: Loc, msg: impl Display) -> T {
        self.unwrap_or_else(|| ice!(loc, "{msg}"))
    }

    fn unwrap_or_ice_with<D: Display>(self, loc: Loc, msg: impl FnOnce() -> D) -> T {
        self.unwrap_or_else(|| ice!(loc, "{}", msg()))
    }
}

impl<T, E: Display> UnwrapOrIce<T> for std::result::Result<T, E> {
    fn unwrap_or_ice(self, loc: Loc, msg: impl Display) -> T {
        match self {
            Ok(v) => v,
            Err(e) => ice!(loc, "{msg}: {e}"),
        }
    }

    fn unwrap_or_ice_with<D: Display>(self, loc: Loc, msg: impl FnOnce() -> D) -> T {
        self.unwrap_or_else(|e| ice!(loc, "{}: {e}", msg()))
    }
}
