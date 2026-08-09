use crate::{
    diagnostics::{Error, ErrorKind, Result},
    err,
    model::{Lit, Loc, Located, LocatedExt, Token, TokenKind, TokenValue, Ty},
};
use std::rc::Rc;

pub struct Lexer {
    source: Vec<char>,
    index: usize,
    row: usize,
    bol: usize,
}

impl Lexer {
    pub const fn new() -> Self {
        Self {
            source: Vec::new(),
            index: 0,
            row: 0,
            bol: 0,
        }
    }

    pub fn lex(&mut self, source: &str) -> Result<Vec<Located<Token>>> {
        self.source = source.chars().collect();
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
            if c == '(' && self.next(1) == Some(')') {
                tokens.push(Token::new(TokenKind::Ty, TokenValue::Ty(Ty::Unit)).at(self.loc()));
                self.advance();
                self.advance();
                continue;
            }
            tokens.push(self.consume_token(c)?.at(self.loc()));
            self.advance();
        }
        Ok(tokens)
    }

    fn consume(&mut self, c: char) -> bool {
        if matches!(self.next(1), Some(cc) if cc == c) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn current(&self) -> Option<char> {
        self.source.get(self.index).copied()
    }

    fn next(&self, n: usize) -> Option<char> {
        self.source.get(self.index + n).copied()
    }

    const fn advance(&mut self) {
        self.index += 1;
    }

    fn loc(&self) -> Rc<Loc> {
        Rc::new(Loc {
            row: self.row,
            col: self.index.saturating_sub(self.bol),
        })
    }

    fn consume_token(&mut self, c: char) -> Result<Token> {
        Ok(Token::new(
            match c {
                '{' => TokenKind::LeftBrace,
                '}' => TokenKind::RightBrace,
                '[' => TokenKind::LeftBracket,
                ']' => TokenKind::RightBracket,
                '(' => TokenKind::LeftParenthesis,
                ')' => TokenKind::RightParenthesis,
                '&' => TokenKind::Ampersand,
                '!' => {
                    if self.consume('=') {
                        TokenKind::BangEqual
                    } else {
                        TokenKind::Bang
                    }
                }
                '^' => TokenKind::Caret,
                '|' => TokenKind::Pipe,
                '+' => TokenKind::Plus,
                '-' => TokenKind::Minus,
                '*' => {
                    if self.consume('*') {
                        TokenKind::StarStar
                    } else {
                        TokenKind::Star
                    }
                }
                '/' => TokenKind::Slash,
                '%' => TokenKind::Percent,
                '=' => {
                    if self.consume('=') {
                        TokenKind::EqualEqual
                    } else {
                        TokenKind::Equal
                    }
                }
                '<' => {
                    if self.consume('=') {
                        TokenKind::LessEqual
                    } else {
                        TokenKind::Less
                    }
                }
                '>' => {
                    if self.consume('=') {
                        TokenKind::GreaterEqual
                    } else {
                        TokenKind::Greater
                    }
                }
                '@' => TokenKind::At,
                ':' => TokenKind::Colon,
                ',' => TokenKind::Comma,
                '$' => TokenKind::Dollar,
                '.' => TokenKind::Dot,
                '#' => TokenKind::Hash,
                '?' => TokenKind::QuestionMark,
                ';' => TokenKind::Semicolon,
                '_' => TokenKind::Underscore,
                '\'' => {
                    return err!(
                        ErrorKind::ReservedToken,
                        self.loc(),
                        "The single quote ' is reseved for future use.",
                    );
                }
                '"' => return self.consume_string(),
                _ => {
                    return if c.is_ascii_digit() {
                        self.consume_number()
                    } else if c.is_alphabetic() || c == '_' {
                        Ok(self.consume_ident())
                    } else {
                        return err!(
                            ErrorKind::UnknownToken,
                            self.loc(),
                            format!("Unknown token: {c}"),
                        );
                    };
                }
            },
            TokenValue::None,
        ))
    }

    fn consume_ident(&mut self) -> Token {
        let start = self.index;

        while let Some(c) = self.next(1) {
            if !c.is_alphanumeric() && c != '_' {
                break;
            }
            self.advance();
        }

        let ident: String = self.source[start..=self.index].iter().collect();

        match ident.as_str() {
            "proc" => Token::new(TokenKind::Proc, TokenValue::None),
            "if" => Token::new(TokenKind::If, TokenValue::None),
            "then" => Token::new(TokenKind::Then, TokenValue::None),
            "elif" => Token::new(TokenKind::Elif, TokenValue::None),
            "else" => Token::new(TokenKind::Else, TokenValue::None),
            "true" => Token::new(TokenKind::Literal, TokenValue::Literal(Lit::Bool(true))),
            "false" => Token::new(
                TokenKind::Literal,
                TokenValue::Literal(Lit::Bool(false)),
            ),
            "pub" => Token::new(TokenKind::Pub, TokenValue::None),
            "use" => Token::new(TokenKind::Use, TokenValue::None),
            "Bool" => Token::new(TokenKind::Ty, TokenValue::Ty(Ty::Bool)),
            "Float" => Token::new(TokenKind::Ty, TokenValue::Ty(Ty::Float)),
            "Int" => Token::new(TokenKind::Ty, TokenValue::Ty(Ty::Int)),
            "String" => Token::new(TokenKind::Ty, TokenValue::Ty(Ty::Str)),
            _ => Token::new(TokenKind::Ident, TokenValue::Ident(ident)),
        }
    }

    fn consume_number(&mut self) -> Result<Token> {
        let start = self.index;

        while let Some(c) = self.next(1) {
            if !c.is_ascii_digit() {
                break;
            }
            self.advance();
        }

        if self.consume('.') {
            match self.next(2) {
                Some(c) if c.is_ascii_digit() => {
                    while let Some(c) = self.next(1) {
                        if !c.is_ascii_digit() {
                            break;
                        }
                        self.advance();
                    }

                    let number = self.source[start..=self.index].iter().collect::<String>();

                    return Ok(Token::new(
                        TokenKind::Literal,
                        TokenValue::Literal(Lit::Float(
                            number
                                .parse()
                                .map_err(|_| Error::new(ErrorKind::NotANumber, self.loc()))?,
                        )),
                    ));
                }
                _ => (),
            }
        }

        let number = self.source[start..=self.index].iter().collect::<String>();

        Ok(Token::new(
            TokenKind::Literal,
            TokenValue::Literal(Lit::Int(
                number
                    .parse()
                    .map_err(|_| Error::new(ErrorKind::NotANumber, self.loc()))?,
            )),
        ))
    }

    fn consume_string(&mut self) -> Result<Token> {
        let start = self.index + 1;
        while let Some(c) = self.next(1) {
            self.advance();
            if c == '"' {
                return Ok(Token::new(
                    TokenKind::Literal,
                    TokenValue::Literal(Lit::Str(
                        self.source[start..self.index].iter().collect(),
                    )),
                ));
            }
        }
        err!(
            ErrorKind::UnterminatedString,
            self.loc(),
            "Expected a \" after this string.",
        )
    }
}
