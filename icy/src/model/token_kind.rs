use std::fmt::{Display, Formatter};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    LeftBrace,
    RightBrace,
    LeftBracket,
    RightBracket,
    LeftParenthesis,
    RightParenthesis,
    Plus,
    Minus,
    Star,
    StarStar,
    Slash,
    Percent,
    Ampersand,
    Caret,
    Pipe,
    Bang,
    BangEqual,
    Equal,
    EqualEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    At,
    Colon,
    Comma,
    Dollar,
    Dot,
    Hash,
    QuestionMark,
    Semicolon,
    Underscore,
    Proc,
    If,
    Then,
    Elif,
    Else,
    Pub,
    Use,
    Ident,
    Literal,
    Ty,
}

impl Display for TokenKind {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            Self::LeftBrace => "{",
            Self::RightBrace => "}",
            Self::LeftBracket => "[",
            Self::RightBracket => "]",
            Self::LeftParenthesis => "(",
            Self::RightParenthesis => ")",
            Self::Plus => "+",
            Self::Minus => "-",
            Self::Star => "*",
            Self::StarStar => "**",
            Self::Slash => "/",
            Self::Percent => "%",
            Self::Ampersand => "&",
            Self::Caret => "^",
            Self::Pipe => "|",
            Self::Bang => "!",
            Self::BangEqual => "!=",
            Self::Equal => "=",
            Self::EqualEqual => "==",
            Self::Less => "<",
            Self::LessEqual => "<=",
            Self::Greater => ">",
            Self::GreaterEqual => ">=",
            Self::At => "@",
            Self::Colon => ":",
            Self::Comma => ",",
            Self::Dollar => "$",
            Self::Dot => ".",
            Self::Hash => "#",
            Self::QuestionMark => "?",
            Self::Semicolon => ";",
            Self::Underscore => "_",
            Self::Proc => "proc",
            Self::If => "if",
            Self::Then => "then",
            Self::Elif => "elif",
            Self::Else => "else",
            Self::Pub => "pub",
            Self::Use => "use",
            Self::Ident => "identifier",
            Self::Literal => "literal",
            Self::Ty => "type",
        };
        write!(f, "{s}")
    }
}

impl TokenKind {
    pub const fn can_start_pattern(self) -> bool {
        matches!(
            self,
            Self::LeftBracket | Self::Literal | Self::Ident | Self::Underscore
        )
    }

    pub const fn is_primary(self) -> bool {
        matches!(self, Self::Literal | Self::LeftParenthesis | Self::Ident)
    }

    pub const fn is_operator(self) -> bool {
        matches!(
            self,
            Self::Ampersand
                | Self::Caret
                | Self::Pipe
                | Self::Plus
                | Self::Minus
                | Self::Star
                | Self::StarStar
                | Self::Slash
                | Self::Percent
                | Self::BangEqual
                | Self::Equal
                | Self::EqualEqual
                | Self::Less
                | Self::LessEqual
                | Self::Greater
                | Self::GreaterEqual
                | Self::At
                | Self::Colon
                | Self::Hash
        )
    }

    pub const fn can_start_expr(self) -> bool {
        matches!(
            self,
            Self::Ident
                | Self::Bang
                | Self::Minus
                | Self::LeftParenthesis
                | Self::LeftBracket
                | Self::Literal
                | Self::If
        )
    }
}
