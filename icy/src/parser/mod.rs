mod clause;
mod precedence;
mod print;
mod source_expr;
mod source_pat;
mod source_signature;
mod source_stmt;
mod source_type;

pub use clause::Clause;
pub use precedence::Precedence;
pub use print::Pretty;
pub use source_expr::SourceExpr;
pub use source_pat::SourcePat;
pub use source_signature::SourceSignature;
pub use source_stmt::SourceStmt;
pub use source_type::SourceType;

use crate::{
    diagnostics::{ErrorKind, Result, UnwrapOrIce as _},
    err,
    lexer::{Token, TokenKind},
    model::{BinOp, Lit, Loc, Located, LocatedExt as _, UnaryOp},
};
use std::path::PathBuf;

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

pub fn parse(tokens: Vec<Located<Token>>) -> Result<Vec<Located<SourceStmt>>> {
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

    fn parse(&mut self) -> Result<Vec<Located<SourceStmt>>> {
        let mut stmts: Vec<Located<SourceStmt>> = vec![];

        while !self.is_eof() {
            let stmt = self.parse_stmt()?;
            Self::merge_function_clause(&mut stmts, stmt)?;
        }
        Ok(stmts)
    }

    fn merge_function_clause(
        stmts: &mut Vec<Located<SourceStmt>>,
        stmt: Located<SourceStmt>,
    ) -> Result<()> {
        if let SourceStmt::FunctionDefinition { name, clauses } = stmt.node {
            if let Some(last) = stmts.last_mut()
                && let SourceStmt::FunctionDefinition {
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
            stmts.push(SourceStmt::FunctionDefinition { name, clauses }.at(stmt.loc));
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
        if !self.current_is(TokenKind::LowerIdent) {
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

    fn parse_stmt(&mut self) -> Result<Located<SourceStmt>> {
        let stmt = self.parse_use()?;
        self.consume_semicolon()?;
        Ok(stmt)
    }

    fn parse_use(&mut self) -> Result<Located<SourceStmt>> {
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
        let first = self.current_or_eof()?.try_lower_ident()?;
        let mut end = first.loc;
        path.push(&first.node);
        self.advance();

        let mut name = Some(first);
        while self.current_is(TokenKind::Dot) {
            self.advance();
            if self.current_is(TokenKind::Star) {
                name = None;
                end = self.current_loc()?;
                self.advance();
                break;
            }
            let segment = self.current_or_eof()?.try_lower_ident()?;
            end = segment.loc;
            path.push(&segment.node);
            name = Some(segment);
            self.advance();
        }

        if name.is_none() && self.current_is(TokenKind::Dot) {
            return err!(
                ErrorKind::ExpectedIdentifier,
                self.current_loc()?,
                "`*` must be the final segment of a `use` path"
            );
        }

        path.set_extension("icy");
        let loc = loc.merge(end);

        Ok(SourceStmt::Use {
            path: Located { node: path, loc },
            name,
            public,
        }
        .at(loc))
    }

    fn parse_impure(&mut self) -> Result<Located<SourceStmt>> {
        if !self.current_is(TokenKind::Impure) {
            return self.parse_enum();
        }

        let loc = self.current_loc()?;
        self.advance();

        try_consume!(self, TokenKind::LeftBrace);

        let mut stmts = Vec::new();

        while !self.current_is(TokenKind::RightBrace) {
            Self::merge_function_clause(&mut stmts, self.parse_stmt()?)?;
        }

        let loc = loc.merge(self.current_loc()?);
        self.advance();

        Ok(SourceStmt::Impure(stmts).at(loc))
    }

    fn parse_block(&mut self) -> Result<Located<SourceExpr>> {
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
                node: SourceStmt::Expr(expr),
                loc,
            }) => expr.at(loc),
            Some(other) => {
                stmts.push(other);
                SourceExpr::Lit(Lit::Unit).at(end)
            }
            None => SourceExpr::Lit(Lit::Unit).at(end),
        };

        Ok(SourceExpr::Block {
            stmts,
            result: Box::new(result),
        }
        .at(loc.merge(end)))
    }

    fn parse_enum(&mut self) -> Result<Located<SourceStmt>> {
        if !self.current_is(TokenKind::Enum) {
            return self.parse_struct();
        }

        let loc = self.current_loc()?;
        self.advance();

        let name = self.current_or_eof()?.try_upper_ident()?;
        self.advance();

        let mut params = Vec::new();
        while self.current_is(TokenKind::LowerIdent) {
            params.push(self.current_or_eof()?.try_lower_ident()?);
            self.advance();
        }

        try_consume!(self, TokenKind::LeftBrace);

        let mut variants = Vec::new();

        while let Some(i) = self.current()
            && i.node.kind() == TokenKind::UpperIdent
        {
            variants.push(i.try_upper_ident()?);
            self.advance();
            if self.current_is(TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }

        let loc = loc.merge(self.current_loc()?);
        try_consume!(self, TokenKind::RightBrace);

        Ok(SourceStmt::Enum {
            name,
            params,
            variants,
        }
        .at(loc))
    }

    fn parse_struct(&mut self) -> Result<Located<SourceStmt>> {
        if !self.current_is(TokenKind::Struct) {
            return self.parse_declaration();
        }

        let loc = self.current_loc()?;
        self.advance();

        let name = self.current_or_eof()?.try_upper_ident()?;
        self.advance();

        let mut params = Vec::new();
        while self.current_is(TokenKind::LowerIdent) {
            params.push(self.current_or_eof()?.try_lower_ident()?);
            self.advance();
        }

        try_consume!(self, TokenKind::LeftBrace);
        let mut fields = Vec::new();

        while self.current_is(TokenKind::LowerIdent) {
            let field = self.current_or_eof()?.try_lower_ident()?;
            self.advance();
            try_consume!(self, TokenKind::Colon);
            let ty = self.parse_type()?;

            fields.push((field, ty));
            if self.current_is(TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }

        let loc = loc.merge(self.current_loc()?);
        try_consume!(self, TokenKind::RightBrace);

        Ok(SourceStmt::Struct {
            name,
            params,
            fields,
        }
        .at(loc))
    }

    fn parse_declaration(&mut self) -> Result<Located<SourceStmt>> {
        if !self.next_is(1, TokenKind::Colon) {
            return self.parse_definition();
        }

        let name = self.current_or_eof()?.try_lower_ident()?;

        self.advance();
        self.advance();

        let mut params = Vec::new();
        let mut ret = self.parse_type()?;
        while let SourceType::Arrow { param, ret: next } = ret.node {
            params.push(*param);
            ret = *next;
        }

        let loc = name.loc.merge(ret.loc);
        Ok(SourceStmt::FunctionDeclaration {
            name,
            signature: SourceSignature { params, ret },
        }
        .at(loc))
    }

    fn parse_type(&mut self) -> Result<Located<SourceType>> {
        let mut ty = self.parse_type_atom()?;
        if self.current_starts_type_atom() {
            let loc = ty.loc;
            let SourceType::Named { path, mut args } = ty.node else {
                return err!(
                    ErrorKind::UnsupportedExpr,
                    loc,
                    "Only a named type can take type arguments"
                );
            };
            while self.current_starts_type_atom() {
                args.push(self.parse_type_atom()?);
            }
            let end = args.last().map_or(loc, |arg| arg.loc);
            ty = SourceType::Named { path, args }.at(loc.merge(end));
        }
        if !self.current_is(TokenKind::RightArrow) {
            return Ok(ty);
        }
        self.advance();
        let ret = self.parse_type()?;
        let loc = ty.loc.merge(ret.loc);
        Ok(SourceType::Arrow {
            param: Box::new(ty),
            ret: Box::new(ret),
        }
        .at(loc))
    }

    fn current_starts_type_atom(&self) -> bool {
        self.current().is_some_and(|token| {
            matches!(
                token.node.kind(),
                TokenKind::LowerIdent
                    | TokenKind::UpperIdent
                    | TokenKind::LeftBracket
                    | TokenKind::LeftParenthesis
            )
        })
    }

    fn parse_type_atom(&mut self) -> Result<Located<SourceType>> {
        let token = self.current_or_eof()?;
        let loc = token.loc;

        let ty = match token.node {
            Token::LowerIdent(name) => {
                self.advance();
                if self.current_is(TokenKind::Dot) {
                    return self.parse_named_type_path(name.at(loc), loc);
                }
                SourceType::Var(name.at(loc))
            }
            Token::UpperIdent(name) => {
                self.advance();
                if self.current_is(TokenKind::Dot) {
                    return self.parse_named_type_path(name.at(loc), loc);
                }
                SourceType::Named {
                    path: vec![name.at(loc)],
                    args: Vec::new(),
                }
            }
            Token::LeftBracket => {
                self.advance();
                let elements = self.parse_type()?;
                let loc = loc.merge(self.current_loc()?);
                try_consume!(self, TokenKind::RightBracket);
                return Ok(SourceType::List(Box::new(elements)).at(loc));
            }
            Token::LeftParenthesis => {
                self.advance();
                if self.current_is(TokenKind::RightParenthesis) {
                    self.advance();
                    SourceType::Unit
                } else {
                    let inner = self.parse_type()?;
                    let end = self.current_loc()?;
                    try_consume!(self, TokenKind::RightParenthesis);
                    return Ok(inner.node.at(loc.merge(end)));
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

    fn parse_named_type_path(
        &mut self,
        first: Located<String>,
        loc: Loc,
    ) -> Result<Located<SourceType>> {
        let (path, last_is_upper) = self.parse_path_segments(first)?;
        let last = path
            .last()
            .unwrap_or_ice(loc, "a named type path must have at least one segment");
        if !last_is_upper {
            return err!(
                ErrorKind::ExpectedUpperIdentifier,
                last.loc,
                "a type path must end with a type name, not a module name"
            );
        }

        let end = last.loc;
        Ok(SourceType::Named {
            path,
            args: Vec::new(),
        }
        .at(loc.merge(end)))
    }

    fn parse_pattern(&mut self) -> Result<Located<SourcePat>> {
        let first = self.parse_pattern_atom()?;
        if !self.current_is(TokenKind::Pipe) {
            return Ok(first);
        }
        let loc = first.loc;
        let mut patterns = vec![first];
        while self.current_is(TokenKind::Pipe) {
            self.advance();
            patterns.push(self.parse_pattern_atom()?);
        }
        let loc = loc.merge(patterns.last().unwrap().loc);
        Ok(SourcePat::Group { patterns }.at(loc))
    }

    fn parse_pattern_atom(&mut self) -> Result<Located<SourcePat>> {
        let c = self.current_or_eof()?;
        match c.node {
            Token::Underscore => {
                self.advance();
                Ok(SourcePat::Any.at(c.loc))
            }
            Token::LowerIdent(name) => {
                self.advance();
                if self.current_is(TokenKind::Dot) {
                    return self.parse_ctor_pattern(name.at(c.loc), c.loc);
                }
                Ok(SourcePat::Param(name).at(c.loc))
            }
            Token::UpperIdent(name) => {
                self.advance();
                self.parse_ctor_pattern(name.at(c.loc), c.loc)
            }
            Token::Lit(value) => {
                self.advance();
                Ok(SourcePat::Lit(value).at(c.loc))
            }
            Token::LeftBracket => {
                self.advance();
                let mut patterns = Vec::new();
                while !self.current_is(TokenKind::RightBracket) {
                    patterns.push(self.parse_pattern()?);
                    if !self.current_is(TokenKind::RightBracket) {
                        try_consume!(self, TokenKind::Comma);
                    }
                }
                let loc = c.loc.merge(self.current_loc()?);
                self.advance();
                Ok(patterns
                    .into_iter()
                    .rev()
                    .fold(SourcePat::EmptyList.at(loc), |xs, x| {
                        let cons_loc = x.loc.merge(xs.loc);
                        SourcePat::Cons {
                            x: Box::new(x),
                            xs: Box::new(xs),
                        }
                        .at(cons_loc)
                    }))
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

    fn parse_ctor_pattern(
        &mut self,
        first: Located<String>,
        loc: Loc,
    ) -> Result<Located<SourcePat>> {
        let (path, _) = self.parse_path_segments(first)?;
        let last = path
            .last()
            .unwrap_or_ice(loc, "a constructor pattern must have at least one segment");
        let end = last.loc;
        Ok(SourcePat::Ctor { path }.at(loc.merge(end)))
    }

    fn current_is_cons_pattern(&self) -> bool {
        self.current()
            .is_some_and(|t| matches!(t.node, Token::LowerIdent(ref name) if name == "cons"))
            && self
                .next(1)
                .is_some_and(|t| t.node.kind().can_start_pattern())
    }

    fn parse_cons_pattern(&mut self) -> Result<Located<SourcePat>> {
        let loc = self.current_loc()?;
        self.advance();
        let x = self.parse_pattern_atom()?;
        let xs = self.parse_pattern_atom()?;
        let loc = loc.merge(xs.loc);
        Ok(SourcePat::Cons {
            x: Box::new(x),
            xs: Box::new(xs),
        }
        .at(loc))
    }

    fn parse_definition(&mut self) -> Result<Located<SourceStmt>> {
        if !self.looks_like_definition() {
            let expr = self.parse_expr(Precedence::None)?;
            return Ok(SourceStmt::Expr(expr.node).at(expr.loc));
        }

        let name = self.current_or_eof()?.try_lower_ident()?;

        self.advance();

        let mut patterns = Vec::new();
        while self.current_or_eof()?.node.kind().can_start_pattern() {
            patterns.push(self.parse_pattern()?);
        }

        let loc = name.loc;
        try_consume!(self, TokenKind::Equal);

        let body = self.parse_expr(Precedence::None)?;
        let loc = loc.merge(body.loc);

        Ok(SourceStmt::FunctionDefinition {
            name,
            clauses: vec![Clause { patterns, body }],
        }
        .at(loc))
    }

    fn parse_lambda(&mut self) -> Result<Located<SourceExpr>> {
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
            curried = SourceExpr::Lambda {
                pattern,
                body: Box::new(curried),
            }
            .at(loc);
        }
        Ok(curried)
    }

    fn parse_path_segments(
        &mut self,
        first: Located<String>,
    ) -> Result<(Vec<Located<String>>, bool)> {
        let mut path = vec![first];
        let mut last_is_upper = false;
        while self.current_is(TokenKind::Dot) {
            self.advance();
            let token = self.current_or_eof()?;
            last_is_upper = matches!(token.node, Token::UpperIdent(_));
            let segment = token.try_ident()?;
            self.advance();
            path.push(segment);
        }
        Ok((path, last_is_upper))
    }

    fn parse_path_or_struct_lit(&mut self, first: Located<String>) -> Result<Located<SourceExpr>> {
        let loc = first.loc;
        let (path, last_is_upper) = self.parse_path_segments(first)?;
        let last = path
            .last()
            .unwrap_or_ice(loc, "a path must have at least one segment");
        let loc = loc.merge(last.loc);

        if last_is_upper && self.current_is(TokenKind::LeftBrace) {
            self.parse_struct_lit(path, loc)
        } else {
            Ok(SourceExpr::Path { path }.at(loc))
        }
    }

    fn parse_struct_lit(
        &mut self,
        path: Vec<Located<String>>,
        loc: Loc,
    ) -> Result<Located<SourceExpr>> {
        try_consume!(self, TokenKind::LeftBrace);

        let mut fields = Vec::new();
        while !self.current_is(TokenKind::RightBrace) {
            let field = self.current_or_eof()?.try_lower_ident()?;
            self.advance();
            try_consume!(self, TokenKind::Colon);
            let value = self.parse_expr(Precedence::None)?;
            fields.push((field, value));

            if self.current_is(TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }

        let loc = loc.merge(self.current_loc()?);
        try_consume!(self, TokenKind::RightBrace);

        Ok(SourceExpr::StructLit { path, fields }.at(loc))
    }

    fn parse_expr(&mut self, precedence: Precedence) -> Result<Located<SourceExpr>> {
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
                left = SourceExpr::Call {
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

    fn parse_prefix(&mut self) -> Result<Located<SourceExpr>> {
        let token = self.current_or_eof()?;

        if token.node.kind().can_start_pattern() && self.looks_like_lambda() {
            return self.parse_lambda();
        }

        match token.node {
            Token::Bang => {
                self.advance();
                let right = self.parse_expr(Precedence::Prefix)?;
                let loc = token.loc.merge(right.loc);
                Ok(SourceExpr::Unary {
                    op: UnaryOp::Not.at(token.loc),
                    expr: Box::new(right),
                }
                .at(loc))
            }
            Token::Minus => {
                self.advance();
                let right = self.parse_expr(Precedence::Prefix)?;
                let loc = token.loc.merge(right.loc);
                Ok(SourceExpr::Unary {
                    op: UnaryOp::Neg.at(token.loc),
                    expr: Box::new(right),
                }
                .at(loc))
            }
            Token::LowerIdent(name) => {
                self.advance();
                if self.current_is(TokenKind::Dot) {
                    self.parse_path_or_struct_lit(name.at(token.loc))
                } else {
                    Ok(SourceExpr::Ident(name).at(token.loc))
                }
            }
            Token::UpperIdent(name) => {
                self.advance();
                if self.current_is(TokenKind::Dot) {
                    self.parse_path_or_struct_lit(name.at(token.loc))
                } else if self.current_is(TokenKind::LeftBrace) {
                    self.parse_struct_lit(vec![name.at(token.loc)], token.loc)
                } else {
                    Ok(SourceExpr::Ident(name).at(token.loc))
                }
            }
            Token::LeftParenthesis => {
                self.advance();
                if self.current_is(TokenKind::RightParenthesis) {
                    let loc = token.loc.merge(self.current_loc()?);
                    self.advance();
                    Ok(SourceExpr::Lit(Lit::Unit).at(loc))
                } else {
                    let expr = self.parse_expr(Precedence::None)?;
                    try_consume!(self, TokenKind::RightParenthesis);
                    Ok(expr)
                }
            }
            Token::LeftBracket => {
                self.advance();
                let mut elements: Vec<Located<SourceExpr>> = Vec::new();
                while !self.current_is(TokenKind::RightBracket) {
                    let expr = self.parse_expr(Precedence::None)?;
                    elements.push(expr);

                    if !self.current_is(TokenKind::RightBracket) {
                        try_consume!(self, TokenKind::Comma);
                    }
                }
                let loc = token.loc.merge(self.current_loc()?);
                self.advance();
                Ok(SourceExpr::List { elements }.at(loc))
            }
            Token::Lit(value) => {
                self.advance();
                Ok(SourceExpr::Lit(value).at(token.loc))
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
        left: Located<SourceExpr>,
        precedence: Precedence,
    ) -> Result<Located<SourceExpr>> {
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

        Ok(SourceExpr::Binary {
            left: Box::new(left),
            op,
            right: Box::new(right),
        }
        .at(loc))
    }

    fn parse_if(&mut self) -> Result<Located<SourceExpr>> {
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
        Ok(SourceExpr::If {
            branches,
            otherwise,
        }
        .at(loc))
    }
}
