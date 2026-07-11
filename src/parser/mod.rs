pub mod precedence;

pub use precedence::Precedence;

use crate::{
    diagnostics::{Error, ErrorKind, Result},
    err,
    model::{Expr, Loc, Located, LocatedExt, Stmt, Token, TokenKind},
};
use std::{path::PathBuf, rc::Rc};

macro_rules! consume {
    ($self:expr, $kind:path, $loc:expr) => {
        if !$self.current_is($kind) {
            return err!(
                ErrorKind::ExpectedExpr,
                $loc,
                format!("Expected {:?}, found {:?}", $kind, $self.current())
            );
        }
        $self.advance();
    };
}

pub struct Parser {
    tokens: Vec<Located<Token>>,
    index: usize,
}

impl Parser {
    pub const fn new() -> Self {
        Self {
            tokens: vec![],
            index: 0,
        }
    }

    pub fn parse(&mut self, tokens: Vec<Located<Token>>) -> Result<Vec<Located<Stmt>>> {
        self.tokens = tokens;
        let mut stmts = vec![];

        while !self.is_eof() {
            let stmt = self.parse_stmt()?;
            stmts.push(stmt);
        }
        Ok(stmts)
    }

    fn current(&self) -> Option<Located<Token>> {
        self.tokens.get(self.index).cloned()
    }

    fn current_loc(&self) -> Result<Rc<Loc>> {
        Ok(self.current_or_eof()?.loc)
    }

    fn next(&self, n: usize) -> Option<Located<Token>> {
        self.tokens.get(self.index + n).cloned()
    }

    const fn advance(&mut self) {
        self.index += 1;
    }

    fn current_is(&self, kind: TokenKind) -> bool {
        self.current().is_some_and(|t| t.node.kind == kind)
    }

    fn next_is(&self, n: usize, kind: TokenKind) -> bool {
        self.next(n).is_some_and(|t| t.node.kind == kind)
    }

    const fn is_eof(&self) -> bool {
        self.index >= self.tokens.len()
    }

    fn is_end_of_expr(&self) -> bool {
        self.is_eof() || self.current_is(TokenKind::Semicolon)
    }

    fn current_or_eof(&self) -> Result<Located<Token>> {
        Ok(self.current().ok_or(ErrorKind::UnexpectedEndOfFile)?)
    }

    fn consume_semicolon(&mut self) -> Result<Located<Token>> {
        let token = self.current_or_eof()?;
        match token.node.kind {
            TokenKind::Semicolon => {
                self.advance();
                Ok(token)
            }
            _ => err!(ErrorKind::UnterminatedStmt, token.loc, "Expected Semicolon"),
        }
    }

    fn parse_stmt(&mut self) -> Result<Located<Stmt>> {
        let parse_use = self.parse_use();
        self.consume_semicolon()?;
        parse_use
    }

    fn parse_use(&mut self) -> Result<Located<Stmt>> {
        let loc = self.current_loc()?;

        if !self.current_is(TokenKind::Use) && !self.current_is(TokenKind::Pub) {
            return self.parse_procedure();
        }

        let public = self.current_is(TokenKind::Pub);
        if public {
            self.advance();
            if !self.current_is(TokenKind::Use) {
                return err!(
                    ErrorKind::StrayVisibilityModifier,
                    loc,
                    "Pub modifier without use statement"
                );
            }
        }

        self.advance();

        let mut path = PathBuf::from(".");
        let first = self.current_or_eof()?;
        let mut name = first.node.get_identifier_name().ok_or_else(|| {
            Error::with_help(
                ErrorKind::ExpectedExpr,
                first.loc,
                "Expected identifier after use",
            )
        })?;
        path.push(&name);
        self.advance();

        while self.current_is(TokenKind::Dot) {
            self.advance();
            let next = self.current_or_eof()?;
            name = next.node.get_identifier_name().ok_or_else(|| {
                Error::with_help(
                    ErrorKind::ExpectedExpr,
                    next.loc,
                    "Expected identifier after . in import path",
                )
            })?;
            path.push(&name);
            self.advance();
        }

        path.set_extension("icy");

        Ok(Stmt::Use {
            path: Located {
                node: Rc::from(path.as_path()),
                loc: loc.clone(),
            },
            name,
            public,
        }
        .at(loc))
    }

    fn parse_procedure(&mut self) -> Result<Located<Stmt>> {
        if !self.current_is(TokenKind::Proc) {
            return self.parse_declaration();
        }
        self.advance();

        let name = self.current_or_eof()?;
        let loc = name.loc.clone();

        if name.node.kind != TokenKind::Identifier {
            return err!(
                ErrorKind::MissingIdentifier,
                loc,
                "The proc keyword must be followed by the procedure name",
            );
        }

        self.advance();

        consume!(self, TokenKind::LeftBrace, self.current_loc()?);

        let mut stmts = Vec::new();

        while !self.current_is(TokenKind::RightBrace) {
            stmts.push(self.parse_stmt()?);
        }

        self.advance();

        Ok(Stmt::Procedure { name, stmts }.at(loc))
    }

    fn parse_declaration(&mut self) -> Result<Located<Stmt>> {
        if !self.next_is(1, TokenKind::Colon) {
            return self.parse_definition();
        }

        let name = self.current_or_eof()?;

        let loc = name.loc.clone();

        match name.node.kind {
            TokenKind::Identifier => {
                self.advance();
                self.advance();
                let mut types = vec![];
                while self.current_is(TokenKind::Underscore)
                    || self.current_is(TokenKind::Identifier)
                {
                    let token = self.current_or_eof()?;
                    self.advance();
                    types.push(token);
                }
                Ok(Stmt::FunctionDeclaration { name, types }.at(loc))
            }
            _ => err!(
                ErrorKind::ExpectedExpr,
                loc,
                "Expected identifier at the start of a function declaration",
            ),
        }
    }

    fn parse_definition(&mut self) -> Result<Located<Stmt>> {
        if !self.current_is(TokenKind::Identifier)
            || self.tokens[self.index..]
                .iter()
                .find(|t| !t.node.kind.is_primary())
                .is_none_or(|t| t.node.kind != TokenKind::Equal)
        {
            let expr = self.parse_expr(Precedence::None)?;
            let loc = expr.loc.clone();
            return Ok(Stmt::Expr { expr }.at(loc));
        }

        let name = self.current_or_eof()?;

        self.advance();

        if self.current_is(TokenKind::Identifier) {
            let mut parameters = vec![];

            while let Some(t) = self.current() {
                if !t.node.kind.is_primary() {
                    break;
                }
                parameters.push(t);
                self.advance();
            }

            self.advance();

            let body = self.parse_expr(Precedence::None)?;
            let loc = body.loc.clone();
            Self::curry_definition(name, parameters, body, loc)
        } else {
            self.advance();
            let body = self.parse_expr(Precedence::None)?;
            let loc = body.loc.clone();
            Ok(Stmt::VariableDefinition { name, body }.at(loc))
        }
    }

    fn curry_definition(
        name: Located<Token>,
        parameters: Vec<Located<Token>>,
        body: Located<Expr>,
        loc: Rc<Loc>,
    ) -> Result<Located<Stmt>> {
        let mut curried_lambda = body;

        let mut parameters = parameters.into_iter();
        let Some(first) = parameters.next() else {
            return err!(
                ErrorKind::MissingParameter,
                loc,
                "Expected at least one parameter in a function definition"
            );
        };

        for parameter in parameters.rev() {
            curried_lambda = Expr::Lambda {
                param: parameter,
                body: Box::new(curried_lambda),
            }
            .at(loc.clone());
        }

        Ok(Stmt::FunctionDefinition {
            name,
            parameter: first,
            body: curried_lambda,
        }
        .at(loc))
    }

    fn parse_lambda(&mut self) -> Result<Located<Expr>> {
        let mut parameters = vec![];
        let mut loc = self.current_loc()?;

        while self.current_is(TokenKind::Identifier) {
            let parameter = self.current_or_eof()?;
            loc = parameter.loc.clone();
            parameters.push(parameter);
            self.advance();
        }

        consume!(self, TokenKind::Dollar, loc);

        let body = self.parse_expr(Precedence::None)?;

        let mut curried_lambda = body;
        for parameter in parameters.into_iter().rev() {
            curried_lambda = Expr::Lambda {
                param: parameter,
                body: Box::new(curried_lambda),
            }
            .at(loc.clone());
        }

        Ok(curried_lambda)
    }

    fn parse_member(&mut self, mut expr: Located<Expr>) -> Result<Located<Expr>> {
        while self.current_is(TokenKind::Dot) {
            self.advance();
            let field = self.current_or_eof()?;
            let loc = field.loc.clone();
            let field = field.node.get_identifier_name().ok_or_else(|| {
                Error::with_help(
                    ErrorKind::ExpectedExpr,
                    field.loc,
                    format!(
                        "Expected an identifier after '.' in member access but found {}",
                        field.node.kind
                    ),
                )
            })?;

            self.advance();
            expr = Expr::Member {
                receiver: Box::new(expr),
                field: field.at(loc.clone()),
            }
            .at(loc)
        }
        Ok(expr)
    }

    fn parse_expr(&mut self, precedence: Precedence) -> Result<Located<Expr>> {
        let mut left = self.parse_prefix()?;

        while !self.is_end_of_expr() {
            if self.current_is(TokenKind::If) && Precedence::Conditional > precedence {
                self.advance();
                left = self.parse_if()?;
                continue;
            }

            if let Some(token) = self.current() {
                let current_precedence = Precedence::from(token.node.kind);
                if current_precedence > precedence {
                    left = self.parse_infix(left, current_precedence)?;
                    continue;
                }
            }

            if self.current().is_some_and(|t| t.node.kind.can_start_expr())
                && !self.current().is_some_and(|t| t.node.kind.is_operator())
                && Precedence::Application > precedence
            {
                let loc = left.loc.clone();
                left = Expr::Call {
                    function: Box::new(left),
                    arg: Box::new(self.parse_prefix()?),
                }
                .at(loc);
                continue;
            }

            break;
        }

        Ok(left)
    }

    fn parse_prefix(&mut self) -> Result<Located<Expr>> {
        let token = self.current_or_eof()?;
        let loc = token.loc.clone();

        match token.node.kind {
            TokenKind::Bang | TokenKind::Minus => {
                self.advance();
                let right = self.parse_expr(Precedence::Prefix)?;
                Ok(Expr::Unary {
                    op: token,
                    expr: Box::new(right),
                }
                .at(loc))
            }

            TokenKind::Identifier => {
                if self.current_is(TokenKind::Identifier)
                    && self.tokens[self.index..]
                        .iter()
                        .find(|t| t.node.kind != TokenKind::Identifier)
                        .is_some_and(|t| t.node.kind == TokenKind::Dollar)
                {
                    self.parse_lambda()
                } else {
                    self.advance();
                    let mut expr = Expr::Identifier { token }.at(loc);
                    expr = self.parse_member(expr)?;
                    Ok(expr)
                }
            }

            TokenKind::LeftParenthesis => {
                self.advance();
                let expr = self.parse_expr(Precedence::None)?;
                consume!(self, TokenKind::RightParenthesis, loc);
                Ok(expr)
            }
            TokenKind::True
            | TokenKind::False
            | TokenKind::Null
            | TokenKind::Float
            | TokenKind::Integer
            | TokenKind::String
            | TokenKind::Underscore => {
                self.advance();
                Ok(Expr::Literal { token }.at(loc))
            }
            TokenKind::If => {
                self.advance();
                self.parse_if()
            }
            _ => err!(
                ErrorKind::ExpectedExpr,
                loc,
                format!("Unexpected token in expression")
            ),
        }
    }

    fn parse_infix(
        &mut self,
        left: Located<Expr>,
        precedence: Precedence,
    ) -> Result<Located<Expr>> {
        let operator = self.current_or_eof()?;
        self.advance();

        let right = self.parse_expr(precedence)?;
        let loc = operator.loc.clone();

        Ok(Expr::Binary {
            left: Box::new(left),
            op: operator,
            right: Box::new(right),
        }
        .at(loc))
    }

    fn parse_if(&mut self) -> Result<Located<Expr>> {
        let token = self.current_or_eof()?;
        let loc = token.loc;
        let condition = self.parse_expr(Precedence::None)?;

        consume!(self, TokenKind::Then, loc);

        let body = self.parse_expr(Precedence::None)?;

        let mut branches = vec![(condition, body)];
        while self.current_is(TokenKind::Elif) {
            self.advance();
            let condition = self.parse_expr(Precedence::None)?;

            consume!(self, TokenKind::Then, loc);

            let body = self.parse_expr(Precedence::None)?;
            branches.push((condition, body));
        }

        consume!(self, TokenKind::Else, loc);

        Ok(Expr::If {
            branches,
            otherwise: Box::new(self.parse_expr(Precedence::None)?),
        }
        .at(loc))
    }
}
