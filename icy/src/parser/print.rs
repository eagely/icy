use crate::parser::{UnresolvedExpr, UnresolvedPat, UnresolvedStmt};
use std::fmt::{self, Display, Formatter};

pub struct Pretty<'a, T>(pub &'a T);

fn stmt(f: &mut Formatter<'_>, st: &UnresolvedStmt, depth: usize) -> fmt::Result {
    let pad = "  ".repeat(depth);
    match st {
        UnresolvedStmt::Expr(e) => {
            write!(f, "{pad}")?;
            expr(f, e, 0)?;
            writeln!(f)
        }
        UnresolvedStmt::Impure(stmts) => {
            writeln!(f, "{pad}impure {{")?;
            for inner in stmts {
                stmt(f, &inner.node, depth + 1)?;
            }
            writeln!(f, "{pad}}}")
        }
        UnresolvedStmt::Use { path, name, public } => {
            writeln!(
                f,
                "{pad}{}use {} ({})",
                if *public { "pub " } else { "" },
                name.node,
                path.node.display()
            )
        }
        UnresolvedStmt::FunctionDeclaration { name, signature } => {
            writeln!(f, "{pad}{} : {}", name.node, signature)
        }
        UnresolvedStmt::FunctionDefinition { name, clauses } => {
            for c in clauses {
                write!(f, "{pad}{}", name.node)?;
                for p in &c.patterns {
                    write!(f, " ")?;
                    pat(f, &p.node, true)?;
                }
                write!(f, " = ")?;
                expr(f, &c.body.node, 0)?;
                writeln!(f)?;
            }
            Ok(())
        }
    }
}

// prec: 0 = top level, 1 = operand of an operator, 2 = call argument
fn expr(f: &mut Formatter<'_>, e: &UnresolvedExpr, prec: u8) -> fmt::Result {
    match e {
        UnresolvedExpr::Lit(l) => write!(f, "{l}"),
        UnresolvedExpr::Ident(name) => write!(f, "{name}"),
        UnresolvedExpr::List { elements } => {
            write!(f, "[")?;
            for (i, x) in elements.iter().enumerate() {
                if i > 0 {
                    write!(f, ", ")?;
                }
                expr(f, &x.node, 0)?;
            }
            write!(f, "]")
        }
        UnresolvedExpr::Unary { op, expr: inner } => {
            let paren = prec >= 2;
            if paren {
                write!(f, "(")?;
            }
            write!(f, "{}", op.node)?;
            expr(f, &inner.node, 2)?;
            if paren {
                write!(f, ")")?;
            }
            Ok(())
        }
        UnresolvedExpr::Binary { left, op, right } => {
            let paren = prec >= 1;
            if paren {
                write!(f, "(")?;
            }
            expr(f, &left.node, 1)?;
            write!(f, " {} ", op.node)?;
            expr(f, &right.node, 1)?;
            if paren {
                write!(f, ")")?;
            }
            Ok(())
        }
        UnresolvedExpr::Call { .. } => {
            let mut args = Vec::new();
            let mut cur = e;
            while let UnresolvedExpr::Call { function, arg } = cur {
                args.push(&arg.node);
                cur = &function.node;
            }
            let paren = prec >= 2;
            if paren {
                write!(f, "(")?;
            }
            expr(f, cur, 2)?;
            for a in args.iter().rev() {
                write!(f, " ")?;
                expr(f, a, 2)?;
            }
            if paren {
                write!(f, ")")?;
            }
            Ok(())
        }
        UnresolvedExpr::If {
            branches,
            otherwise,
        } => {
            let paren = prec >= 1;
            if paren {
                write!(f, "(")?;
            }
            for (i, (c, b)) in branches.iter().enumerate() {
                write!(f, "{}", if i == 0 { "if " } else { " elif " })?;
                expr(f, &c.node, 0)?;
                write!(f, " then ")?;
                expr(f, &b.node, 0)?;
            }
            write!(f, " else ")?;
            expr(f, &otherwise.node, 0)?;
            if paren {
                write!(f, ")")?;
            }
            Ok(())
        }
        UnresolvedExpr::Lambda { pattern, body } => {
            let paren = prec >= 1;
            if paren {
                write!(f, "(")?;
            }
            pat(f, &pattern.node, true)?;
            write!(f, " $ ")?;
            expr(f, &body.node, 0)?;
            if paren {
                write!(f, ")")?;
            }
            Ok(())
        }
        UnresolvedExpr::Block { stmts, result } => {
            writeln!(f, "{{")?;
            for st in stmts {
                stmt(f, &st.node, 1)?;
            }
            write!(f, "  ")?;
            expr(f, &result.node, 0)?;
            writeln!(f)?;
            write!(f, "}}")
        }
        UnresolvedExpr::Path { segments, item } => {
            for s in segments {
                write!(f, "{}.", s.node)?;
            }
            write!(f, "{}", item.node)
        }
    }
}

fn pat(f: &mut Formatter<'_>, p: &UnresolvedPat, atom: bool) -> fmt::Result {
    match p {
        UnresolvedPat::Any => write!(f, "_"),
        UnresolvedPat::EmptyList => write!(f, "[]"),
        UnresolvedPat::Lit(l) => write!(f, "{l}"),
        UnresolvedPat::Param(name) => write!(f, "{name}"),
        UnresolvedPat::Cons { x, xs } => {
            if atom {
                write!(f, "(")?;
            }
            write!(f, "cons ")?;
            pat(f, &x.node, true)?;
            write!(f, " ")?;
            pat(f, &xs.node, true)?;
            if atom {
                write!(f, ")")?;
            }
            Ok(())
        }
        UnresolvedPat::Group { patterns } => {
            if atom {
                write!(f, "(")?;
            }
            for (i, q) in patterns.iter().enumerate() {
                if i > 0 {
                    write!(f, " | ")?;
                }
                pat(f, &q.node, true)?;
            }
            if atom {
                write!(f, ")")?;
            }
            Ok(())
        }
    }
}

impl Display for Pretty<'_, UnresolvedStmt> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        stmt(f, self.0, 0)
    }
}

impl Display for Pretty<'_, UnresolvedExpr> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        expr(f, self.0, 0)
    }
}
