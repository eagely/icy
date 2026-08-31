use crate::{
    diagnostics::{ErrorKind, Result},
    err, error,
    model::{Lit, Loc, Located, LocatedExt as _, Token, Ty},
};
use std::rc::Rc;

pub fn lex(source: &str) -> Result<Vec<Located<Token>>> {
    let mut lexer = Lexer::new(source);
    lexer.lex()
}

struct Lexer {
    source: Vec<char>,
    index: usize,
    row: usize,
    bol: usize,
}

impl Lexer {
    fn new(source: &str) -> Self {
        Self {
            source: source.chars().collect(),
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
            if c == '(' && self.next(1) == Some(')') {
                tokens.push(Token::Ty(Ty::Unit).at(self.loc()));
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
        Ok(match c {
            '{' => Token::LeftBrace,
            '}' => Token::RightBrace,
            '[' => Token::LeftBracket,
            ']' => Token::RightBracket,
            '(' => Token::LeftParenthesis,
            ')' => Token::RightParenthesis,
            '&' => Token::Ampersand,
            '!' => {
                if self.consume('=') {
                    Token::BangEqual
                } else {
                    Token::Bang
                }
            }
            '^' => Token::Caret,
            '|' => Token::Pipe,
            '+' => Token::Plus,
            '-' => Token::Minus,
            '*' => {
                if self.consume('*') {
                    Token::StarStar
                } else {
                    Token::Star
                }
            }
            '/' => Token::Slash,
            '%' => Token::Percent,
            '=' => {
                if self.consume('=') {
                    Token::EqualEqual
                } else {
                    Token::Equal
                }
            }
            '<' => {
                if self.consume('=') {
                    Token::LessEqual
                } else {
                    Token::Less
                }
            }
            '>' => {
                if self.consume('=') {
                    Token::GreaterEqual
                } else {
                    Token::Greater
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
            '_' => Token::Underscore,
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
                    Ok(self.consume_ident_or_keyword())
                } else {
                    err!(
                        ErrorKind::UnknownToken,
                        self.loc(),
                        format!("Unknown token: {c}")
                    )
                };
            }
        })
    }

    fn consume_ident_or_keyword(&mut self) -> Token {
        let start = self.index;

        while let Some(c) = self.next(1) {
            if !c.is_alphanumeric() && c != '_' {
                break;
            }
            self.advance();
        }

        let raw: String = self.source[start..=self.index].iter().collect();

        match raw.as_str() {
            "impure" => Token::Impure,
            "if" => Token::If,
            "then" => Token::Then,
            "elif" => Token::Elif,
            "else" => Token::Else,
            "true" => Token::Lit(Lit::Bool(true)),
            "false" => Token::Lit(Lit::Bool(false)),
            "pub" => Token::Pub,
            "use" => Token::Use,
            "Bool" => Token::Ty(Ty::Bool),
            "Float" => Token::Ty(Ty::Float),
            "Int" => Token::Ty(Ty::Int),
            "String" => Token::Ty(Ty::Str),
            _ => Token::Ident(raw),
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

                    return Ok(Token::Lit(Lit::Float(
                        number
                            .parse()
                            .map_err(|_| error!(ErrorKind::NotANumber, self.loc()))?,
                    )));
                }
                _ => (),
            }
        }

        let number = self.source[start..=self.index].iter().collect::<String>();

        Ok(Token::Lit(Lit::Int(
            number
                .parse()
                .map_err(|_| error!(ErrorKind::NotANumber, self.loc()))?,
        )))
    }

    fn consume_string(&mut self) -> Result<Token> {
        let start = self.index + 1;
        while let Some(c) = self.next(1) {
            self.advance();
            if c == '"' {
                return Ok(Token::Lit(Lit::Str(
                    self.source[start..self.index].iter().collect(),
                )));
            }
        }
        err!(
            ErrorKind::UnterminatedString,
            self.loc(),
            "Expected a \" after this string.",
        )
    }
}
