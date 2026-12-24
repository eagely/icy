use std::{
    cmp::{max, min},
    fmt::{Debug, Display, Formatter},
};

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub struct Loc {
    pub file: &'static str,
    pub start_row: u32,
    pub start_col: u32,
    pub end_row: u32,
    pub end_col: u32,
}

impl Loc {
    pub const fn new(
        file: &'static str,
        start_row: u32,
        start_col: u32,
        end_row: u32,
        end_col: u32,
    ) -> Self {
        Self {
            file,
            start_row,
            start_col,
            end_row,
            end_col,
        }
    }

    pub const fn zero() -> Self {
        Self {
            file: "",
            start_row: 0,
            start_col: 0,
            end_row: 0,
            end_col: 0,
        }
    }

    pub fn merge(&self, other: Self) -> Self {
        let (start_row, start_col) = min(
            (self.start_row, self.start_col),
            (other.start_row, other.start_col),
        );

        let (end_row, end_col) = max((self.end_row, self.end_col), (other.end_row, other.end_col));
        Self {
            file: self.file,
            start_row,
            start_col,
            end_row,
            end_col,
        }
    }
}

impl Debug for Loc {
    fn fmt(&self, f: &mut Formatter) -> std::fmt::Result {
        if !self.file.is_empty() {
            write!(f, "{}:", self.file)?;
        }
        if (self.start_row, self.start_col) == (self.end_row, self.end_col) {
            write!(f, "{}:{}", self.start_row + 1, self.start_col + 1)
        } else {
            write!(
                f,
                "{}:{} - {}:{}",
                self.start_row + 1,
                self.start_col + 1,
                self.end_row + 1,
                self.end_col + 1
            )
        }
    }
}

impl Display for Loc {
    fn fmt(&self, f: &mut Formatter) -> std::fmt::Result {
        Debug::fmt(self, f)
    }
}
