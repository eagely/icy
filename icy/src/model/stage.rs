use clap::ValueEnum;
use std::{io::IsTerminal as _, path::Path};

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum Stage {
    All,
    Parser,
    Resolver,
    Checker,
    Core,
    Mono,
}

impl Stage {
    pub fn title(self) -> &'static str {
        match self {
            Self::Parser => "Parsed AST",
            Self::Resolver => "Resolved AST",
            Self::Checker => "Checked AST",
            Self::Core => "Core AST",
            Self::Mono => "Mono AST",
            Self::All => unreachable!(),
        }
    }

    fn color(self) -> &'static str {
        match self {
            Self::Parser => "1;34",
            Self::Resolver => "1;35",
            Self::Checker => "1;32",
            Self::Core => "1;33",
            Self::Mono => "1;31",
            Self::All => unreachable!(),
        }
    }

    pub fn header(self, module: &Path) -> String {
        let title = format!("{} ({})", self.title(), module.display());
        if std::io::stderr().is_terminal() {
            format!("\x1b[{}m{}:\x1b[0m", self.color(), title)
        } else {
            format!("{title}:")
        }
    }

    pub fn section(self, out: &mut String, path: &Path) {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&self.header(path));
        out.push('\n');
    }
}
impl From<Stage> for u8 {
    fn from(value: Stage) -> Self {
        match value {
            Stage::All => 31,
            Stage::Parser => 1,
            Stage::Resolver => 2,
            Stage::Checker => 4,
            Stage::Core => 8,
            Stage::Mono => 16,
        }
    }
}
