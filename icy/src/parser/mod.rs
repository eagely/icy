mod clause;
mod precedence;
mod print;
mod unresolved_expr;
mod unresolved_pat;
mod unresolved_stmt;

pub use clause::Clause;
pub use precedence::Precedence;
pub use print::Pretty;
pub use unresolved_expr::UnresolvedExpr;
pub use unresolved_pat::UnresolvedPat;
pub use unresolved_stmt::UnresolvedStmt;

use crate::{
    diagnostics::{ErrorKind, Result, UnwrapOrIce as _},
    err,
    lexer::{Token, TokenKind},
    model::{BinOp, Lit, Loc, Located, LocatedExt as _, Ty, TyVar, UnaryOp},
    resolver::Signature,
};
use std::{collections::HashMap, path::PathBuf};

macro_rules! try_consume {
    ($self:expr, $kind:path) => {
        if !$self.current_is($kind) {
            return err!(
                ErrorKind::ExpectedExpr,
                $self.current_loc()?,
                format!("Expected {:?}, found {:?}", $kind, $self.current_or_eof()?,)
            );
        }
        $self.advance();
    };
}

pub fn parse(tokens: Vec<Located<Token>>) -> Result<Vec<Located<UnresolvedStmt>>> {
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

    fn parse(&mut self) -> Result<Vec<Located<UnresolvedStmt>>> {
        let mut stmts: Vec<Located<UnresolvedStmt>> = vec![];

        while !self.is_eof() {
            let stmt = self.parse_stmt()?;
            Self::merge_function_clause(&mut stmts, stmt)?;
        }
        Ok(stmts)
    }

    fn merge_function_clause(
        stmts: &mut Vec<Located<UnresolvedStmt>>,
        stmt: Located<UnresolvedStmt>,
    ) -> Result<()> {
        if let UnresolvedStmt::FunctionDefinition { name, clauses } = stmt.node {
            if let Some(last) = stmts.last_mut()
                && let UnresolvedStmt::FunctionDefinition {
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
                last.loc = last.loc.merge(stmt.loc);
                return Ok(());
            }
            stmts.push(UnresolvedStmt::FunctionDefinition { name, clauses }.at(stmt.loc));
        } else {
            stmts.push(stmt);
        }

        Ok(())
    }

    fn current(&self) -> Option<Located<Token>> {
        self.tokens.get(self.index).cloned()
    }

    fn current_loc(&self) -> Result<Loc> {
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

    /// Checks whether the upcoming tokens form a sequence of patterns followed by `terminator`.
    /// Does not consume tokens.
    fn lookahead_patterns(&mut self, terminator: TokenKind) -> bool {
        let saved = self.index;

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

        let result = ok && self.current_is(terminator);
        self.index = saved;
        result
    }

    fn looks_like_definition(&mut self) -> bool {
        if !self.current_is(TokenKind::Ident) {
            return false;
        }

        let saved = self.index;
        self.advance();
        let result = self.lookahead_patterns(TokenKind::Equal);
        self.index = saved;
        result
    }

    fn looks_like_lambda(&mut self) -> bool {
        self.lookahead_patterns(TokenKind::RightArrow)
    }

    fn parse_stmt(&mut self) -> Result<Located<UnresolvedStmt>> {
        let stmt = self.parse_use()?;
        self.consume_semicolon()?;
        Ok(stmt)
    }

    fn parse_use(&mut self) -> Result<Located<UnresolvedStmt>> {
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
        let loc = loc.merge(name.loc);

        Ok(UnresolvedStmt::Use {
            path: Located { node: path, loc },
            name,
            public,
        }
        .at(loc))
    }

    fn parse_impure(&mut self) -> Result<Located<UnresolvedStmt>> {
        if !self.current_is(TokenKind::Impure) {
            return self.parse_declaration();
        }

        let loc = self.current_loc()?;
        self.advance();

        try_consume!(self, TokenKind::LeftBrace);

        let mut stmts = Vec::new();

        while !self.current_is(TokenKind::RightBrace) {
            Self::merge_function_clause(&mut stmts, self.parse_stmt()?)?;
        }

        self.advance();

        Ok(UnresolvedStmt::Impure(stmts).at(loc))
    }

    fn parse_block(&mut self) -> Result<Located<UnresolvedExpr>> {
        let loc = self.current_loc()?;
        try_consume!(self, TokenKind::LeftBrace);

        let mut stmts = Vec::new();
        while !self.current_is(TokenKind::RightBrace) {
            Self::merge_function_clause(&mut stmts, self.parse_stmt()?)?;
        }
        let end = self.current_loc()?;
        self.advance();

        let result = match stmts.pop() {
            Some(Located {
                node: UnresolvedStmt::Expr(expr),
                loc,
            }) => expr.at(loc),
            Some(other) => {
                stmts.push(other);
                UnresolvedExpr::Lit(Lit::Unit).at(end)
            }
            None => UnresolvedExpr::Lit(Lit::Unit).at(end),
        };

        Ok(UnresolvedExpr::Block {
            stmts,
            result: Box::new(result),
        }
        .at(loc.merge(end)))
    }

    fn parse_declaration(&mut self) -> Result<Located<UnresolvedStmt>> {
        if !self.next_is(1, TokenKind::Colon) {
            return self.parse_definition();
        }

        let name = self.current_or_eof()?.try_ident()?;

        self.advance();
        self.advance();

        let mut vars = HashMap::new();

        let mut params = Vec::new();
        let mut ty = self.parse_ty(&mut vars)?;
        while !self.current_is(TokenKind::Semicolon) && !self.is_eof() {
            params.push(ty);
            ty = self.parse_ty(&mut vars)?;
        }
        let ret = ty;

        let loc = name.loc.merge(ret.loc);
        Ok(UnresolvedStmt::FunctionDeclaration {
            name,
            signature: Signature { params, ret },
        }
        .at(loc))
    }

    fn parse_ty(&mut self, vars: &mut HashMap<String, TyVar>) -> Result<Located<Ty>> {
        let token = self.current_or_eof()?;
        let loc = token.loc;

        let ty = match token.node {
            Token::Ident(name) => {
                self.advance();
                match name.as_str() {
                    "Bool" => Ty::Bool,
                    "Float" => Ty::Float,
                    "Int" => Ty::Int,
                    "Str" => Ty::Str,
                    _ => Ty::Var(vars.entry(name).or_insert_with(TyVar::fresh).clone()),
                }
            }
            Token::LeftParenthesis => {
                self.advance();
                if self.current_is(TokenKind::RightParenthesis) {
                    self.advance();
                    Ty::Unit
                } else {
                    let inner = self.parse_ty(vars)?;
                    try_consume!(self, TokenKind::RightParenthesis);
                    inner.node
                }
            }
            other => {
                return err!(
                    ErrorKind::ExpectedExpr,
                    loc,
                    format!("Expected type, found {other:?}")
                );
            }
        };

        Ok(ty.at(loc))
    }

    fn parse_pattern(&mut self) -> Result<Located<UnresolvedPat>> {
        let first = self.parse_single_pattern()?;
        if !self.current_is(TokenKind::Pipe) {
            return Ok(first);
        }
        let loc = first.loc;
        let mut patterns = vec![first];
        while self.current_is(TokenKind::Pipe) {
            self.advance();
            patterns.push(self.parse_single_pattern()?);
        }
        let loc = loc.merge(patterns.last().unwrap().loc);
        Ok(UnresolvedPat::Group { patterns }.at(loc))
    }

    fn parse_single_pattern(&mut self) -> Result<Located<UnresolvedPat>> {
        let c = self.current_or_eof()?;
        match c.node {
            Token::Underscore => {
                self.advance();
                Ok(UnresolvedPat::Any.at(c.loc))
            }
            Token::Ident(name) => {
                self.advance();
                Ok(UnresolvedPat::Param(name).at(c.loc))
            }
            Token::Lit(value) => {
                self.advance();
                Ok(UnresolvedPat::Lit(value).at(c.loc))
            }
            Token::LeftBracket if self.next_is(1, TokenKind::RightBracket) => {
                self.advance();
                self.advance();
                Ok(UnresolvedPat::EmptyList.at(c.loc))
            }
            Token::LeftParenthesis => {
                self.advance();
                let inner = if self.current_is_cons_pattern() {
                    self.parse_cons_pattern()?
                } else {
                    self.parse_pattern()?
                };
                try_consume!(self, TokenKind::RightParenthesis);
                Ok(inner)
            }
            _ => err!(ErrorKind::NotAPattern, c.loc),
        }
    }

    fn current_is_cons_pattern(&self) -> bool {
        self.current()
            .is_some_and(|t| matches!(t.node, Token::Ident(ref name) if name == "cons"))
            && self
                .next(1)
                .is_some_and(|t| t.node.kind().can_start_pattern())
    }

    fn parse_cons_pattern(&mut self) -> Result<Located<UnresolvedPat>> {
        let loc = self.current_loc()?;
        self.advance();
        let x = self.parse_single_pattern()?;
        let xs = self.parse_single_pattern()?;
        let loc = loc.merge(xs.loc);
        Ok(UnresolvedPat::Cons {
            x: Box::new(x),
            xs: Box::new(xs),
        }
        .at(loc))
    }

    fn parse_definition(&mut self) -> Result<Located<UnresolvedStmt>> {
        if !self.looks_like_definition() {
            let expr = self.parse_expr(Precedence::None)?;
            return Ok(UnresolvedStmt::Expr(expr.node).at(expr.loc));
        }

        let name = self.current_or_eof()?.try_ident()?;

        self.advance();

        let mut patterns = Vec::new();
        while self.current_or_eof()?.node.kind().can_start_pattern() {
            patterns.push(self.parse_pattern()?);
        }

        let loc = name.loc;
        try_consume!(self, TokenKind::Equal);

        let body = self.parse_expr(Precedence::None)?;
        let loc = loc.merge(body.loc);

        Ok(UnresolvedStmt::FunctionDefinition {
            name,
            clauses: vec![Clause { patterns, body }],
        }
        .at(loc))
    }

    fn parse_lambda(&mut self) -> Result<Located<UnresolvedExpr>> {
        let mut patterns = vec![];

        while self.current_or_eof()?.node.kind().can_start_pattern() {
            let pattern = self.parse_pattern()?;
            patterns.push(pattern);
        }

        try_consume!(self, TokenKind::RightArrow);

        let body = self.parse_expr(Precedence::None)?;
        let mut curried = body;
        for pattern in patterns.into_iter().rev() {
            let loc = pattern.loc.merge(curried.loc);
            curried = UnresolvedExpr::Lambda {
                pattern,
                body: Box::new(curried),
            }
            .at(loc);
        }
        Ok(curried)
    }

    fn parse_path(&mut self, first: Located<String>) -> Result<Located<UnresolvedExpr>> {
        let loc = first.loc;
        let mut segments = vec![first];

        while self.current_is(TokenKind::Dot) {
            self.advance();
            let next = self.current_or_eof()?.try_ident()?;
            self.advance();
            segments.push(next);
        }

        let item = segments
            .pop()
            .unwrap_or_ice(loc, "there should always be at least one item in segments");
        let loc = loc.merge(item.loc);

        Ok(UnresolvedExpr::Path { segments, item }.at(loc))
    }

    fn parse_expr(&mut self, precedence: Precedence) -> Result<Located<UnresolvedExpr>> {
        let mut left = self.parse_prefix()?;

        while !self.is_end_of_expr() {
            if self
                .current()
                .is_some_and(|t| t.node.kind().can_start_expr())
                && !self.current().is_some_and(|t| t.node.kind().is_operator())
                && Precedence::Application > precedence
            {
                let arg = Box::new(self.parse_prefix()?);
                let loc = left.loc.merge(arg.loc);
                left = UnresolvedExpr::Call {
                    function: Box::new(left),
                    arg,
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

    fn parse_prefix(&mut self) -> Result<Located<UnresolvedExpr>> {
        let token = self.current_or_eof()?;

        if token.node.kind().can_start_pattern() && self.looks_like_lambda() {
            return self.parse_lambda();
        }

        match token.node {
            Token::Bang => {
                self.advance();
                let right = self.parse_expr(Precedence::Prefix)?;
                let loc = token.loc.merge(right.loc);
                Ok(UnresolvedExpr::Unary {
                    op: UnaryOp::Not.at(token.loc),
                    expr: Box::new(right),
                }
                .at(loc))
            }
            Token::Minus => {
                self.advance();
                let right = self.parse_expr(Precedence::Prefix)?;
                let loc = token.loc.merge(right.loc);
                Ok(UnresolvedExpr::Unary {
                    op: UnaryOp::Neg.at(token.loc),
                    expr: Box::new(right),
                }
                .at(loc))
            }
            Token::Ident(name) => {
                self.advance();
                if self.current_is(TokenKind::Dot) {
                    self.parse_path(name.at(token.loc))
                } else {
                    Ok(UnresolvedExpr::Ident(name).at(token.loc))
                }
            }
            Token::LeftParenthesis => {
                self.advance();
                if self.current_is(TokenKind::RightParenthesis) {
                    let loc = token.loc.merge(self.current_loc()?);
                    self.advance();
                    Ok(UnresolvedExpr::Lit(Lit::Unit).at(loc))
                } else {
                    let expr = self.parse_expr(Precedence::None)?;
                    try_consume!(self, TokenKind::RightParenthesis);
                    Ok(expr)
                }
            }
            Token::LeftBracket => {
                self.advance();
                let mut elements: Vec<Located<UnresolvedExpr>> = Vec::new();
                while !self.current_is(TokenKind::RightBracket) {
                    let expr = self.parse_expr(Precedence::None)?;
                    elements.push(expr);

                    if !self.current_is(TokenKind::RightBracket) {
                        try_consume!(self, TokenKind::Comma);
                    }
                }
                let loc = token.loc.merge(self.current_loc()?);
                self.advance();
                Ok(UnresolvedExpr::List { elements }.at(loc))
            }
            Token::Lit(value) => {
                self.advance();
                Ok(UnresolvedExpr::Lit(value).at(token.loc))
            }
            Token::LeftBrace => self.parse_block(),
            Token::If => self.parse_if(),
            other => err!(
                ErrorKind::ExpectedExpr,
                token.loc,
                format!("Unexpected {other} in expression")
            ),
        }
    }

    fn parse_infix(
        &mut self,
        left: Located<UnresolvedExpr>,
        precedence: Precedence,
    ) -> Result<Located<UnresolvedExpr>> {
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
            Token::RightChevron => BinOp::Gt,
            Token::GreaterEqual => BinOp::Ge,
            Token::LeftChevron => BinOp::Lt,
            Token::LessEqual => BinOp::Le,
            _ => {
                return err!(
                    ErrorKind::UnsupportedExpr,
                    loc,
                    format!("{} is not a valid binary operator", token.node)
                );
            }
        }
        .at(loc);
        self.advance();

        let right = self.parse_expr(precedence)?;
        let loc = left.loc.merge(right.loc);

        Ok(UnresolvedExpr::Binary {
            left: Box::new(left),
            op,
            right: Box::new(right),
        }
        .at(loc))
    }

    fn parse_if(&mut self) -> Result<Located<UnresolvedExpr>> {
        let loc = self.current_loc()?;
        self.advance();
        let condition = self.parse_expr(Precedence::None)?;

        try_consume!(self, TokenKind::Then);

        let body = self.parse_expr(Precedence::None)?;

        let mut branches = vec![(condition, body)];
        while self.current_is(TokenKind::Elif) {
            self.advance();
            let condition = self.parse_expr(Precedence::None)?;

            try_consume!(self, TokenKind::Then);

            let body = self.parse_expr(Precedence::None)?;
            branches.push((condition, body));
        }

        try_consume!(self, TokenKind::Else);

        let otherwise = Box::new(self.parse_expr(Precedence::None)?);
        let loc = loc.merge(otherwise.loc);
        Ok(UnresolvedExpr::If {
            branches,
            otherwise,
        }
        .at(loc))
    }
}
