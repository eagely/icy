use crate::model::Loc;
use std::{
    fmt::{Display, Formatter},
    rc::Rc,
};

#[macro_export]
macro_rules! err {
    ($kind:expr, $loc:expr $(,)?) => {
        Err($crate::diagnostics::Error::new($kind, $loc))
    };
    ($kind:expr, $loc:expr, $help:expr $(,)?) => {
        Err($crate::diagnostics::Error::with_help($kind, $loc, $help))
    };
}

#[derive(Debug, PartialEq, Eq)]
pub enum ErrorKind {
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
    MissingIdentifier,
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
            Self::MissingIdentifier => "Missing identifier",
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

impl Error {
    pub const fn new(kind: ErrorKind, loc: Rc<Loc>) -> Self {
        Self {
            kind,
            loc: Some(loc),
            help: None,
        }
    }

    pub fn with_help(kind: ErrorKind, loc: Rc<Loc>, help: impl Into<String>) -> Self {
        Self {
            kind,
            loc: Some(loc),
            help: Some(help.into()),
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
