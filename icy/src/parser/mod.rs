pub mod precedence;

pub use precedence::Precedence;

use crate::{
    diagnostics::{ErrorKind, Result},
    err,
    model::{
        Clause, Expr, Loc, Located, LocatedExt as _, Pat, Stmt, Token, TokenKind, UnaryOp,
        ops::BinOp,
    },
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

pub fn parse(tokens: Vec<Located<Token>>) -> Result<Vec<Located<Stmt>>> {
    let mut parser = Parser::new(tokens);
    parser.parse()
}

struct Parser {
    tokens: Vec<Located<Token>>,
    index: usize,
}

impl Parser {
    const fn new(tokens: Vec<Located<Token>>) -> Self {
        Self { tokens, index: 0 }
    }

    fn parse(&mut self) -> Result<Vec<Located<Stmt>>> {
        let mut stmts: Vec<Located<Stmt>> = vec![];

        while !self.is_eof() {
            let stmt = self.parse_stmt()?;
            Self::merge_function_clause(&mut stmts, stmt)?;
        }
        Ok(stmts)
    }

    fn merge_function_clause(stmts: &mut Vec<Located<Stmt>>, stmt: Located<Stmt>) -> Result<()> {
        if let Stmt::FunctionDefinition { name, clauses } = stmt.node {
            if let Some(last) = stmts.last_mut()
                && let Stmt::FunctionDefinition {
                    name: last_name,
                    clauses: last_clauses,
                } = &mut last.node
                && last_name.node == name.node
            {
                if clauses
                    .iter()
                    .any(|c| c.patterns.len() != clauses[0].patterns.len())
                {
                    return err!(
                        ErrorKind::InvalidArguments,
                        stmt.loc,
                        "All clauses of a function definition must have matching arity"
                    );
                }
                last_clauses.extend(clauses);
                return Ok(());
            }
            stmts.push(Stmt::FunctionDefinition { name, clauses }.at(stmt.loc));
            Ok(())
        } else {
            stmts.push(stmt);
            Ok(())
        }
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
        self.current().is_some_and(|t| t.node.kind() == kind)
    }

    fn next_is(&self, n: usize, kind: TokenKind) -> bool {
        self.next(n).is_some_and(|t| t.node.kind() == kind)
    }

    const fn is_eof(&self) -> bool {
        self.index >= self.tokens.len()
    }

    fn is_end_of_expr(&self) -> bool {
        self.current_is(TokenKind::Comma) || self.current_is(TokenKind::Semicolon) || self.is_eof()
    }

    fn current_or_eof(&self) -> Result<Located<Token>> {
        Ok(self.current().ok_or(ErrorKind::UnexpectedEndOfFile)?)
    }

    fn consume_semicolon(&mut self) -> Result<Located<Token>> {
        let token = self.current_or_eof()?;
        match token.node.kind() {
            TokenKind::Semicolon => {
                self.advance();
                Ok(token)
            }
            _ => err!(
                ErrorKind::UnterminatedStatement,
                token.loc,
                "Expected Semicolon"
            ),
        }
    }

    fn looks_like_definition(&mut self) -> bool {
        if !self.current_is(TokenKind::Ident) {
            return false;
        }

        let saved = self.index;
        self.advance();

        let mut ok = true;
        while self
            .current_or_eof()
            .is_ok_and(|t| t.node.kind().can_start_pattern())
        {
            if self.parse_pattern().is_err() {
                ok = false;
                break;
            }
        }

        let result = ok && self.current_is(TokenKind::Equal);
        self.index = saved;
        result
    }

    fn parse_stmt(&mut self) -> Result<Located<Stmt>> {
        let stmt = self.parse_use()?;
        self.consume_semicolon()?;
        Ok(stmt)
    }

    fn parse_use(&mut self) -> Result<Located<Stmt>> {
        if !self.current_is(TokenKind::Use) && !self.current_is(TokenKind::Pub) {
            return self.parse_impure();
        }

        let loc = self.current_loc()?;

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
        let first = self.current_or_eof()?.try_ident()?;
        let mut name = first;
        path.push(&name.node);
        self.advance();

        while self.current_is(TokenKind::Dot) {
            self.advance();
            let next = self.current_or_eof()?;
            name = next.try_ident()?;
            path.push(&name.node);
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

    fn parse_impure(&mut self) -> Result<Located<Stmt>> {
        if !self.current_is(TokenKind::Impure) {
            return self.parse_declaration();
        }

        let loc = self.current_loc()?;
        self.advance();

        consume!(self, TokenKind::LeftBrace, self.current_loc()?);

        let mut stmts = Vec::new();

        while !self.current_is(TokenKind::RightBrace) {
            Self::merge_function_clause(&mut stmts, self.parse_stmt()?)?;
        }

        self.advance();

        Ok(Stmt::Impure { stmts }.at(loc))
    }

    fn parse_declaration(&mut self) -> Result<Located<Stmt>> {
        if !self.next_is(1, TokenKind::Colon) {
            return self.parse_definition();
        }

        let name = self.current_or_eof()?.try_ident()?;
        let loc = name.loc.clone();

        self.advance();
        self.advance();
        let mut types = Vec::new();
        loop {
            let token = self.current_or_eof()?;
            let ty = match token.node {
                Token::Ty(ty) => ty,
                _ => break,
            }
            .at(token.loc);
            self.advance();
            types.push(ty);
        }
        Ok(Stmt::FunctionDeclaration { name, types }.at(loc))
    }

    fn parse_pattern(&mut self) -> Result<Located<Pat>> {
        let first = self.parse_single_pattern()?;
        if !self.current_is(TokenKind::Pipe) {
            return Ok(first);
        }
        let loc = first.loc.clone();
        let mut patterns = vec![first];
        while self.current_is(TokenKind::Pipe) {
            self.advance();
            patterns.push(self.parse_single_pattern()?);
        }
        Ok(Pat::Group { patterns }.at(loc))
    }

    fn parse_single_pattern(&mut self) -> Result<Located<Pat>> {
        let c = self.current_or_eof()?;
        let base = match c.node {
            Token::Underscore => {
                self.advance();
                Pat::Any.at(c.loc)
            }
            Token::Ident(name) => {
                self.advance();
                Pat::Param { name: name }.at(c.loc)
            }
            Token::Lit(value) => {
                self.advance();
                Pat::Lit { value }.at(c.loc)
            }
            Token::LeftBracket if self.next_is(1, TokenKind::RightBracket) => {
                self.advance();
                self.advance();
                Pat::EmptyList.at(c.loc)
            }
            _ => {
                return err!(ErrorKind::NotAPattern, c.loc);
            }
        };

        if self.current_is(TokenKind::Colon) {
            self.advance();
            let xs = self.parse_single_pattern()?;
            let loc = base.loc.clone();
            Ok(Pat::Cons {
                x: Box::new(base),
                xs: Box::new(xs),
            }
            .at(loc))
        } else {
            Ok(base)
        }
    }

    fn parse_definition(&mut self) -> Result<Located<Stmt>> {
        if !self.looks_like_definition() {
            let expr = self.parse_expr(Precedence::None)?;
            let loc = expr.loc.clone();
            return Ok(Stmt::Expr { expr }.at(loc));
        }

        let name = self.current_or_eof()?.try_ident()?;

        self.advance();

        if self.current_or_eof()?.node.kind().can_start_pattern() {
            let mut patterns = Vec::new();
            while self.current_or_eof()?.node.kind().can_start_pattern() {
                patterns.push(self.parse_pattern()?);
            }

            let loc = name.loc.clone();
            consume!(self, TokenKind::Equal, loc);

            let body = self.parse_expr(Precedence::None)?;
            let loc = body.loc.clone();

            Ok(Stmt::FunctionDefinition {
                name,
                clauses: vec![Clause { patterns, body }],
            }
            .at(loc))
        } else {
            self.advance();

            let body = self.parse_expr(Precedence::None)?;
            let loc = body.loc.clone();
            Ok(Stmt::VariableDefinition { name, body }.at(loc))
        }
    }

    fn curry(
        patterns: impl DoubleEndedIterator<Item = Located<Pat>>,
        body: Located<Expr>,
    ) -> Located<Expr> {
        let mut curried = body;
        for pattern in patterns.rev() {
            let loc = pattern.loc.clone();
            curried = Expr::Lambda {
                pattern,
                body: Box::new(curried),
            }
            .at(loc);
        }
        curried
    }

    fn parse_lambda(&mut self) -> Result<Located<Expr>> {
        let mut patterns = vec![];
        let mut loc = self.current_loc()?;

        while self.current_or_eof()?.node.kind().can_start_pattern() {
            let pattern = self.parse_pattern()?;
            loc = pattern.loc.clone();
            patterns.push(pattern);
        }

        consume!(self, TokenKind::Dollar, loc);

        Ok(Self::curry(
            patterns.into_iter(),
            self.parse_expr(Precedence::None)?,
        ))
    }

    fn parse_member(&mut self, mut expr: Located<Expr>) -> Result<Located<Expr>> {
        while self.current_is(TokenKind::Dot) {
            self.advance();
            let field = self.current_or_eof()?.try_ident()?;
            let loc = field.loc.clone();

            self.advance();
            expr = Expr::Member {
                receiver: Box::new(expr),
                field,
            }
            .at(loc);
        }
        Ok(expr)
    }

    fn parse_expr(&mut self, precedence: Precedence) -> Result<Located<Expr>> {
        let mut left = self.parse_prefix()?;

        while !self.is_end_of_expr() {
            if self
                .current()
                .is_some_and(|t| t.node.kind().can_start_expr())
                && !self.current().is_some_and(|t| t.node.kind().is_operator())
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
            if let Some(token) = self.current() {
                let current_precedence = Precedence::from(token.node.kind());
                if current_precedence > precedence {
                    left = self.parse_infix(left, current_precedence)?;
                    continue;
                }
            }
            break;
        }

        Ok(left)
    }

    fn parse_prefix(&mut self) -> Result<Located<Expr>> {
        let token = self.current_or_eof()?;
        let loc = token.loc.clone();

        match token.node {
            Token::Bang => {
                self.advance();
                let right = self.parse_expr(Precedence::Prefix)?;
                Ok(Expr::Unary {
                    op: UnaryOp::Not.at(token.loc),
                    expr: Box::new(right),
                }
                .at(loc))
            }
            Token::Minus => {
                self.advance();
                let right = self.parse_expr(Precedence::Prefix)?;
                Ok(Expr::Unary {
                    op: UnaryOp::Neg.at(token.loc),
                    expr: Box::new(right),
                }
                .at(loc))
            }
            Token::Ident(name) => {
                if self.tokens[self.index..]
                    .iter()
                    .find(|t| !t.node.kind().can_start_pattern())
                    .is_some_and(|t| t.node == Token::Dollar)
                {
                    self.parse_lambda()
                } else {
                    self.advance();
                    let mut expr = Expr::Ident {
                        name: name.at(loc.clone()),
                    }
                    .at(loc);
                    expr = self.parse_member(expr)?;
                    Ok(expr)
                }
            }
            Token::LeftParenthesis => {
                self.advance();
                let expr = self.parse_expr(Precedence::None)?;
                consume!(self, TokenKind::RightParenthesis, loc);
                Ok(expr)
            }
            Token::LeftBracket => {
                self.advance();
                let mut elements: Vec<Located<Expr>> = Vec::new();
                while !self.current_is(TokenKind::RightBracket) {
                    let expr = self.parse_expr(Precedence::None)?;
                    if self.current_is(TokenKind::Comma) {
                        self.advance();
                    }
                    elements.push(expr);
                }
                self.advance();
                Ok(Expr::List { elements }.at(loc))
            }
            Token::Lit(value) => {
                self.advance();
                Ok(Expr::Literal {
                    value: value.at(loc.clone()),
                }
                .at(loc))
            }
            Token::If => {
                self.advance();
                self.parse_if()
            }
            other => err!(
                ErrorKind::ExpectedExpr,
                loc,
                format!("Unexpected {other} in expression")
            ),
        }
    }

    fn parse_infix(
        &mut self,
        left: Located<Expr>,
        precedence: Precedence,
    ) -> Result<Located<Expr>> {
        let token = self.current_or_eof()?;
        let loc = token.loc;
        let op = match token.node {
            Token::Plus => BinOp::Add,
            Token::Minus => BinOp::Sub,
            Token::Star => BinOp::Mul,
            Token::StarStar => BinOp::Pow,
            Token::Slash => BinOp::Div,
            Token::Percent => BinOp::Mod,
            Token::Ampersand => BinOp::And,
            Token::Pipe => BinOp::Or,
            Token::Caret => BinOp::Xor,
            Token::BangEqual => BinOp::Ne,
            Token::EqualEqual => BinOp::Eq,
            Token::Greater => BinOp::Gt,
            Token::GreaterEqual => BinOp::Ge,
            Token::Less => BinOp::Lt,
            Token::LessEqual => BinOp::Le,
            _ => {
                return err!(
                    ErrorKind::UnsupportedExpr,
                    loc,
                    format!("{} is not a valid binary operator", token.node)
                );
            }
        }
        .at(loc.clone());
        self.advance();

        let right = self.parse_expr(precedence)?;

        Ok(Expr::Binary {
            left: Box::new(left),
            op,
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
