use crate::model::Loc;
use std::{
    fmt::{Display, Formatter},
    rc::Rc,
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
            help: Some(::std::convert::Into::into($help)),
        }
    };
}

#[macro_export]
macro_rules! err {
    ($($args:tt)*) => {
        Err($crate::error!($($args)*))
    };
}

#[derive(Debug, PartialEq, Eq)]
pub enum ErrorKind {
    BuilderError,
    CircularImport,
    DisallowedImpureCall,
    DivisionByZero,
    DuplicateBinding,
    ExpectedExpr,
    InconsistentBindings,
    InfiniteType,
    InvalidArguments,
    InvalidIdentifier,
    InvalidToken,
    IoError,
    ExpectedIdentifier,
    MissingRuntimeFunction,
    ModuleNotFound,
    ModuleReadError,
    NonExhaustiveMatch,
    NotANumber,
    NotAPattern,
    Overflow,
    ReservedToken,
    StrayVisibilityModifier,
    TypeMismatch,
    UnexpectedEndOfFile,
    UnexpectedVoidReturn,
    UnknownToken,
    UnsupportedExpr,
    UnterminatedStatement,
    UnterminatedString,
}

#[derive(Debug)]
pub struct Error {
    pub kind: ErrorKind,
    pub loc: Option<Rc<Loc>>,
    pub help: Option<String>,
}

impl Display for ErrorKind {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            Self::BuilderError => "Builder error",
            Self::CircularImport => "Circular import",
            Self::DisallowedImpureCall => "Disallowed impure call",
            Self::DivisionByZero => "Division by zero",
            Self::DuplicateBinding => "Duplicate binding",
            Self::ExpectedExpr => "Expected expression",
            Self::InconsistentBindings => "Inconsistent binding",
            Self::InfiniteType => "Infinite type",
            Self::InvalidArguments => "Invalid arguments",
            Self::InvalidIdentifier => "Invalid identifier",
            Self::InvalidToken => "Invalid token",
            Self::IoError => "IO Error",
            Self::ExpectedIdentifier => "Expected identifier",
            Self::MissingRuntimeFunction => "Missing runtime function",
            Self::ModuleNotFound => "Module not found",
            Self::ModuleReadError => "Module read error",
            Self::NonExhaustiveMatch => "Non exhaustive match",
            Self::NotANumber => "Not a number",
            Self::NotAPattern => "Not a pattern",
            Self::Overflow => "Overflow",
            Self::ReservedToken => "Reserved token",
            Self::StrayVisibilityModifier => "Stray visibility modifier",
            Self::TypeMismatch => "Mismatched types",
            Self::UnexpectedEndOfFile => "Unexpected end of file",
            Self::UnexpectedVoidReturn => "Unexpected void return",
            Self::UnknownToken => "UnknownToken",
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
