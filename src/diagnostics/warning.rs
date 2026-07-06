use crate::model::Loc;
use std::{
    fmt::{Display, Formatter},
    rc::Rc,
};

#[derive(Debug, PartialEq, Eq)]
pub enum WarningKind {
    UnusedVariable,
    UnusedFunction,
    UnusedGeneric,
}

impl Display for WarningKind {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            Self::UnusedVariable => "Unused variable",
            Self::UnusedFunction => "Unused function",
            Self::UnusedGeneric => "Unused generic",
        };
        write!(f, "{message}")
    }
}

#[derive(Debug)]
pub struct Warning {
    pub kind: WarningKind,
    pub loc: Option<Rc<Loc>>,
    pub help: Option<String>,
}

impl Display for Warning {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        let loc_str = &self.loc.as_ref().map_or_else(
            || "at unknown loc (probably end of file)".to_string(),
            |loc| format!("at {loc}"),
        );
        if let Some(help) = &self.help {
            write!(f, "Warning: {} {}\nHelp: {}", self.kind, loc_str, help)
        } else {
            write!(f, "Warning: {} {}", self.kind, loc_str)
        }
    }
}

impl Warning {
    pub const fn new(kind: WarningKind, loc: Rc<Loc>) -> Self {
        Self {
            kind,
            loc: Some(loc),
            help: None,
        }
    }

    pub fn with_help(kind: WarningKind, loc: Rc<Loc>, help: impl Into<String>) -> Self {
        Self {
            kind,
            loc: Some(loc),
            help: Some(help.into()),
        }
    }
}
