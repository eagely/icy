mod token;

pub use token::{Token, TokenKind};

use crate::{
    diagnostics::{ErrorKind, Result},
    err, error,
    model::{Lit, Loc, Located, LocatedExt as _},
};

pub fn lex(source: &str, file: &'static str) -> Result<Vec<Located<Token>>> {
    let mut lexer = Lexer::new(source, file);
    lexer.lex()
}

struct Lexer {
    source: Vec<char>,
    file: &'static str,
    index: u32,
    row: u32,
    bol: u32,
}

impl Lexer {
    fn new(source: &str, file: &'static str) -> Self {
        Self {
            source: source.chars().collect(),
            file,
            index: 0,
            row: 0,
            bol: 0,
        }
    }

    fn lex(&mut self) -> Result<Vec<Located<Token>>> {
        let mut tokens = Vec::new();
        while let Some(c) = self.current() {
            if c == '\n' {
                self.row += 1;
                self.bol = self.index + 1;
            }
            if c.is_whitespace() {
                self.advance();
                continue;
            }
            if c == '-' && self.next(1) == Some('-') {
                while let Some(c) = self.current() {
                    if c == '\n' {
                        break;
                    }
                    self.advance();
                }
                continue;
            }

            let (start_row, start_col) = self.pos();
            let token = self.get_token(c)?;
            let (end_row, end_col) = self.pos();
            tokens.push(token.at(Loc::new(self.file, start_row, start_col, end_row, end_col)));
            self.advance();
        }
        Ok(tokens)
    }

    fn consume_if_next(&mut self, c: char) -> bool {
        if matches!(self.next(1), Some(cc) if cc == c) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn current(&self) -> Option<char> {
        self.next(0)
    }

    fn next(&self, n: u32) -> Option<char> {
        self.source.get((self.index + n) as usize).copied()
    }

    const fn advance(&mut self) {
        self.index += 1;
    }

    fn slice(&self, start: u32, end: u32) -> String {
        self.source[start as usize..end as usize].iter().collect()
    }

    const fn pos(&self) -> (u32, u32) {
        (self.row, (self.index - self.bol))
    }

    const fn loc_point(&self) -> Loc {
        let (row, col) = self.pos();
        Loc::new(self.file, row, col, row, col)
    }

    fn get_token(&mut self, c: char) -> Result<Token> {
        Ok(match c {
            '{' => Token::LeftBrace,
            '}' => Token::RightBrace,
            '[' => Token::LeftBracket,
            ']' => Token::RightBracket,
            '(' => Token::LeftParenthesis,
            ')' => Token::RightParenthesis,
            '&' => Token::Ampersand,
            '!' => {
                if self.consume_if_next('=') {
                    Token::BangEqual
                } else {
                    Token::Bang
                }
            }
            '^' => Token::Caret,
            '|' => Token::Pipe,
            '+' => Token::Plus,
            '-' => {
                if self.consume_if_next('>') {
                    Token::RightArrow
                } else {
                    Token::Minus
                }
            }
            '*' => {
                if self.consume_if_next('*') {
                    Token::StarStar
                } else {
                    Token::Star
                }
            }
            '/' => Token::Slash,
            '%' => Token::Percent,
            '=' => {
                if self.consume_if_next('=') {
                    Token::EqualEqual
                } else {
                    Token::Equal
                }
            }
            '<' => {
                if self.consume_if_next('=') {
                    Token::LessEqual
                } else if self.consume_if_next('-') {
                    Token::LeftArrow
                } else {
                    Token::LeftChevron
                }
            }
            '>' => {
                if self.consume_if_next('=') {
                    Token::GreaterEqual
                } else {
                    Token::RightChevron
                }
            }
            '@' => Token::At,
            ':' => Token::Colon,
            ',' => Token::Comma,
            '$' => Token::Dollar,
            '.' => Token::Dot,
            '#' => Token::Hash,
            '?' => Token::QuestionMark,
            ';' => Token::Semicolon,
            '_' if !self
                .next(1)
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') =>
            {
                Token::Underscore
            }
            '\'' => {
                return err!(
                    ErrorKind::ReservedToken,
                    self.loc_point(),
                    "The single quote ' is reserved for future use.",
                );
            }
            '"' => return self.consume_string(),
            _ => {
                return if c.is_ascii_digit() {
                    self.consume_number()
                } else if c.is_ascii_alphabetic() || c == '_' {
                    self.consume_ident_or_keyword()
                } else {
                    err!(
                        ErrorKind::UnknownToken,
                        self.loc_point(),
                        format!("Unknown token: {c}")
                    )
                };
            }
        })
    }

    fn consume_ident_or_keyword(&mut self) -> Result<Token> {
        let start = self.index;
        let (start_row, start_col) = self.pos();

        while let Some(c) = self.next(1) {
            if !c.is_ascii_alphanumeric() && c != '_' {
                break;
            }
            self.advance();
        }

        let raw = self.slice(start, self.index + 1);

        Ok(match raw.as_str() {
            "impure" => Token::Impure,
            "enum" => Token::Enum,
            "struct" => Token::Struct,
            "if" => Token::If,
            "then" => Token::Then,
            "elif" => Token::Elif,
            "else" => Token::Else,
            "true" => Token::Lit(Lit::Bool(true)),
            "false" => Token::Lit(Lit::Bool(false)),
            "pub" => Token::Pub,
            "use" => Token::Use,
            r => match r.chars().nth(0) {
                Some(c) if c.is_uppercase() => Token::UpperIdent(raw),
                Some(c) if c.is_lowercase() || c == '_' => Token::LowerIdent(raw),
                _ => {
                    let (end_row, end_col) = self.pos();
                    return err!(
                        ErrorKind::InvalidIdentifier,
                        Loc::new(self.file, start_row, start_col, end_row, end_col)
                    );
                }
            },
        })
    }

    fn consume_number(&mut self) -> Result<Token> {
        let start_index = self.index;
        let (start_row, start_col) = self.pos();

        while let Some(c) = self.next(1) {
            if !c.is_ascii_digit() {
                break;
            }
            self.advance();
        }

        if self.next(1) == Some('.') && self.next(2).is_some_and(|c| c.is_ascii_digit()) {
            self.advance();

            while let Some(c) = self.next(1) {
                if !c.is_ascii_digit() {
                    break;
                }
                self.advance();
            }

            let number = self.slice(start_index, self.index + 1);
            let (end_row, end_col) = self.pos();

            return Ok(Token::Lit(Lit::Float(number.parse().map_err(|_| {
                error!(
                    ErrorKind::NotANumber,
                    Loc::new(self.file, start_row, start_col, end_row, end_col)
                )
            })?)));
        }

        let number = self.slice(start_index, self.index + 1);
        let (end_row, end_col) = self.pos();

        Ok(Token::Lit(Lit::Int(number.parse().map_err(|_| {
            error!(
                ErrorKind::NotANumber,
                Loc::new(self.file, start_row, start_col, end_row, end_col)
            )
        })?)))
    }

    fn consume_string(&mut self) -> Result<Token> {
        let start = self.loc_point();
        let mut value = String::new();

        while let Some(c) = self.next(1) {
            self.advance();
            if c == '\n' {
                self.row += 1;
                self.bol = self.index + 1;
            }
            match c {
                '"' => return Ok(Token::Lit(Lit::Str(value))),
                '\\' => {
                    let escaped = self.next(1);
                    if escaped.is_some() {
                        self.advance();
                    }
                    match escaped {
                        Some('n') => value.push('\n'),
                        Some('t') => value.push('\t'),
                        Some('r') => value.push('\r'),
                        Some('"') => value.push('"'),
                        Some('\\') => value.push('\\'),
                        Some(other) => {
                            value.push('\\');
                            value.push(other);
                        }
                        None => value.push('\\'),
                    }
                }
                other => value.push(other),
            }
        }

        err!(
            ErrorKind::UnterminatedString,
            start,
            "Expected a \" after this string.",
        )
    }
}
