use crate::model::Loc;
use std::{
    borrow::Cow,
    fmt::{Display, Formatter},
};

#[macro_export]
macro_rules! error {
    ($kind:expr, $loc:expr $(,)?) => {
        $crate::diagnostics::Error {
            kind: $kind,
            loc: Some($loc),
            help: None,
        }
    };
    ($kind:expr, $loc:expr, $help:expr $(,)?) => {
        $crate::diagnostics::Error {
            kind: $kind,
            loc: Some($loc),
            help: Some(::core::convert::Into::into($help)),
        }
    };
}

#[macro_export]
macro_rules! err {
    ($($args:tt)*) => {
        Err($crate::error!($($args)*))
    };
}

#[macro_export]
macro_rules! ice {
    ($loc:expr, $($arg:tt)*) => {{
        eprintln!(
            "internal compiler error at {:?}: {}\n\
             this is a compiler bug, not your code\n\
             if you can reproduce this error by running the same input again, please file an issue at https://codeberg.org/eagely/icy/issues\n\
             otherwise it may be faulty hardware (RAM/CPU) rather than a software bug",
            $loc,
            format_args!($($arg)*)
        );
        std::process::exit(101);
    }};
}

#[derive(Debug, PartialEq, Eq)]
pub enum ErrorKind {
    ArityMismatch,
    CircularImport,
    DisallowedImpureCall,
    DuplicateBinding,
    DuplicateName,
    ExpectedExpr,
    InconsistentBindings,
    InfiniteType,
    InvalidArguments,
    InvalidIdentifier,
    IoError,
    ExpectedIdentifier,
    ExpectedLowerIdentifier,
    ExpectedUpperIdentifier,
    LinkError,
    ModuleNotFound,
    ModuleReadError,
    NonExhaustiveMatch,
    NotANumber,
    NotAPattern,
    Overflow,
    ReservedToken,
    StrayVisibilityModifier,
    ToolchainError,
    TypeMismatch,
    UnitReturn,
    UnexpectedEndOfFile,
    UnknownToken,
    UnsupportedExpr,
    UnterminatedStatement,
    UnterminatedString,
}

#[derive(Debug)]
pub struct Error {
    pub kind: ErrorKind,
    pub loc: Option<Loc>,
    pub help: Option<Cow<'static, str>>,
}

impl Display for ErrorKind {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            Self::ArityMismatch => "Arity mismatch",
            Self::CircularImport => "Circular import",
            Self::DisallowedImpureCall => "Disallowed impure call",
            Self::DuplicateBinding => "Duplicate binding",
            Self::DuplicateName => "Duplicate name",
            Self::ExpectedExpr => "Expected expression",
            Self::InconsistentBindings => "Inconsistent binding",
            Self::InfiniteType => "Infinite type",
            Self::InvalidArguments => "Invalid arguments",
            Self::InvalidIdentifier => "Invalid identifier",
            Self::IoError => "IO error",
            Self::LinkError => "Link error",
            Self::ExpectedIdentifier => "Expected identifier",
            Self::ExpectedLowerIdentifier => "Expected lower identifier",
            Self::ExpectedUpperIdentifier => "Expected upper identifier",
            Self::ModuleNotFound => "Module not found",
            Self::ModuleReadError => "Module read error",
            Self::NonExhaustiveMatch => "Non exhaustive match",
            Self::NotANumber => "Not a number",
            Self::NotAPattern => "Not a pattern",
            Self::Overflow => "Overflow",
            Self::ReservedToken => "Reserved token",
            Self::StrayVisibilityModifier => "Stray visibility modifier",
            Self::ToolchainError => "Toolchain error",
            Self::TypeMismatch => "Mismatched types",
            Self::UnitReturn => "Disallowed `Unit` return",
            Self::UnexpectedEndOfFile => "Unexpected end of file",
            Self::UnknownToken => "Unknown token",
            Self::UnsupportedExpr => "Unsupported expression",
            Self::UnterminatedString => "Unterminated string",
            Self::UnterminatedStatement => "Unterminated statement",
        };
        write!(f, "{message}")
    }
}

impl Display for Error {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        let loc_str = &self.loc.as_ref().map_or_else(
            || "at unknown loc (probably end of file)".to_string(),
            |loc| format!("at {loc}"),
        );

        if let Some(help) = &self.help {
            write!(f, "{} {}\nHelp: {}", self.kind, loc_str, help)
        } else {
            write!(f, "{} {}", self.kind, loc_str)
        }
    }
}

impl From<ErrorKind> for Error {
    fn from(kind: ErrorKind) -> Self {
        Self {
            kind,
            loc: None,
            help: None,
        }
    }
}
