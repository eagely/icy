use crate::{
    diagnostics::{ErrorKind, Result},
    err,
    model::{Lit, Located, LocatedExt as _},
};
use std::fmt::{Display, Formatter};

#[derive(Clone, Debug, PartialEq)]
pub enum Token {
    LeftBrace,
    RightBrace,
    LeftBracket,
    RightBracket,
    LeftParenthesis,
    RightParenthesis,
    LeftChevron,
    RightChevron,
    LeftArrow,
    RightArrow,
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
    LessEqual,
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
    Impure,
    If,
    Then,
    Elif,
    Else,
    Pub,
    Use,
    Ident(String),
    Lit(Lit),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    LeftBrace,
    RightBrace,
    LeftBracket,
    RightBracket,
    LeftParenthesis,
    RightParenthesis,
    LeftChevron,
    RightChevron,
    LeftArrow,
    RightArrow,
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
    LessEqual,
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
    Impure,
    If,
    Then,
    Elif,
    Else,
    Pub,
    Use,
    Ident,
    Literal,
}

impl Token {
    pub const fn kind(&self) -> TokenKind {
        match self {
            Self::LeftBrace => TokenKind::LeftBrace,
            Self::RightBrace => TokenKind::RightBrace,
            Self::LeftBracket => TokenKind::LeftBracket,
            Self::RightBracket => TokenKind::RightBracket,
            Self::LeftParenthesis => TokenKind::LeftParenthesis,
            Self::RightParenthesis => TokenKind::RightParenthesis,
            Self::LeftArrow => TokenKind::LeftArrow,
            Self::RightArrow => TokenKind::RightArrow,
            Self::Plus => TokenKind::Plus,
            Self::Minus => TokenKind::Minus,
            Self::Star => TokenKind::Star,
            Self::StarStar => TokenKind::StarStar,
            Self::Slash => TokenKind::Slash,
            Self::Percent => TokenKind::Percent,
            Self::Ampersand => TokenKind::Ampersand,
            Self::Caret => TokenKind::Caret,
            Self::Pipe => TokenKind::Pipe,
            Self::Bang => TokenKind::Bang,
            Self::BangEqual => TokenKind::BangEqual,
            Self::Equal => TokenKind::Equal,
            Self::EqualEqual => TokenKind::EqualEqual,
            Self::LeftChevron => TokenKind::LeftChevron,
            Self::LessEqual => TokenKind::LessEqual,
            Self::RightChevron => TokenKind::RightChevron,
            Self::GreaterEqual => TokenKind::GreaterEqual,
            Self::At => TokenKind::At,
            Self::Colon => TokenKind::Colon,
            Self::Comma => TokenKind::Comma,
            Self::Dollar => TokenKind::Dollar,
            Self::Dot => TokenKind::Dot,
            Self::Hash => TokenKind::Hash,
            Self::QuestionMark => TokenKind::QuestionMark,
            Self::Semicolon => TokenKind::Semicolon,
            Self::Underscore => TokenKind::Underscore,
            Self::Impure => TokenKind::Impure,
            Self::If => TokenKind::If,
            Self::Then => TokenKind::Then,
            Self::Elif => TokenKind::Elif,
            Self::Else => TokenKind::Else,
            Self::Pub => TokenKind::Pub,
            Self::Use => TokenKind::Use,
            Self::Ident(_) => TokenKind::Ident,
            Self::Lit(_) => TokenKind::Literal,
        }
    }
}

impl Display for Token {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::LeftBrace => write!(f, "{{"),
            Self::RightBrace => write!(f, "}}"),
            Self::LeftBracket => write!(f, "["),
            Self::RightBracket => write!(f, "]"),
            Self::LeftParenthesis => write!(f, "("),
            Self::RightParenthesis => write!(f, ")"),
            Self::LeftArrow => write!(f, "<-"),
            Self::RightArrow => write!(f, "->"),
            Self::Plus => write!(f, "+"),
            Self::Minus => write!(f, "-"),
            Self::Star => write!(f, "*"),
            Self::StarStar => write!(f, "**"),
            Self::Slash => write!(f, "/"),
            Self::Percent => write!(f, "%"),
            Self::Ampersand => write!(f, "&"),
            Self::Caret => write!(f, "^"),
            Self::Pipe => write!(f, "|"),
            Self::Bang => write!(f, "!"),
            Self::BangEqual => write!(f, "!="),
            Self::Equal => write!(f, "="),
            Self::EqualEqual => write!(f, "=="),
            Self::LeftChevron => write!(f, "<"),
            Self::LessEqual => write!(f, "<="),
            Self::RightChevron => write!(f, ">"),
            Self::GreaterEqual => write!(f, ">="),
            Self::At => write!(f, "@"),
            Self::Colon => write!(f, ":"),
            Self::Comma => write!(f, ","),
            Self::Dollar => write!(f, "$"),
            Self::Dot => write!(f, "."),
            Self::Hash => write!(f, "#"),
            Self::QuestionMark => write!(f, "?"),
            Self::Semicolon => write!(f, ";"),
            Self::Underscore => write!(f, "_"),
            Self::Impure => write!(f, "impure"),
            Self::If => write!(f, "if"),
            Self::Then => write!(f, "then"),
            Self::Elif => write!(f, "elif"),
            Self::Else => write!(f, "else"),
            Self::Pub => write!(f, "pub"),
            Self::Use => write!(f, "use"),
            Self::Ident(name) => write!(f, "{name}"),
            Self::Lit(value) => write!(f, "{value:?}"),
        }
    }
}

impl TokenKind {
    pub const fn can_start_pattern(self) -> bool {
        matches!(
            self,
            Self::LeftParenthesis
                | Self::LeftBracket
                | Self::Literal
                | Self::Ident
                | Self::Underscore
        )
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
                | Self::LeftChevron
                | Self::LessEqual
                | Self::RightChevron
                | Self::GreaterEqual
                | Self::At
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
                | Self::LeftBrace
                | Self::Literal
                | Self::If
        )
    }
}

impl Located<Token> {
    pub fn try_ident(self) -> Result<Located<String>> {
        match self.node {
            Token::Ident(name) => Ok(name.at(self.loc)),
            _ => err!(ErrorKind::ExpectedIdentifier, self.loc,),
        }
    }
}
