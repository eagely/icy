use crate::{
    model::Located,
    parser::{SourceExpr, SourcePat, SourceStmt},
};
use std::fmt::{self, Display, Formatter};

pub struct Pretty<'a, T>(pub &'a T);

fn write_path(f: &mut Formatter<'_>, segments: &[Located<String>]) -> fmt::Result {
    for (i, segment) in segments.iter().enumerate() {
        if i > 0 {
            write!(f, ".")?;
        }
        write!(f, "{}", segment.node)?;
    }
    Ok(())
}

fn stmt(f: &mut Formatter<'_>, st: &SourceStmt, depth: usize) -> fmt::Result {
    let pad = "  ".repeat(depth);
    match st {
        SourceStmt::Expr(e) => {
            write!(f, "{pad}")?;
            expr(f, e, 0)?;
            writeln!(f)
        }
        SourceStmt::Impure(stmts) => {
            writeln!(f, "{pad}impure {{")?;
            for inner in stmts {
                stmt(f, &inner.node, depth + 1)?;
            }
            writeln!(f, "{pad}}}")
        }
        SourceStmt::Use { path, name, public } => {
            let name = name.as_ref().map_or("*", |name| name.node.as_str());
            writeln!(
                f,
                "{pad}{}use {name} ({})",
                if *public { "pub " } else { "" },
                path.node.display()
            )
        }
        SourceStmt::FunctionDeclaration { name, signature } => {
            writeln!(f, "{pad}{} : {}", name.node, signature)
        }
        SourceStmt::FunctionDefinition { name, clauses } => {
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
        SourceStmt::Enum {
            name,
            params,
            variants,
        } => {
            write!(f, "{pad}enum {}", name.node)?;
            for param in params {
                write!(f, " {}", param.node)?;
            }
            write!(f, " {{")?;
            for (i, variant) in variants.iter().enumerate() {
                write!(f, "{}{}", if i == 0 { " " } else { ", " }, variant.node)?;
            }
            writeln!(f, " }}")
        }
        SourceStmt::Struct {
            name,
            params,
            fields,
        } => {
            write!(f, "{pad}struct {}", name.node)?;
            for param in params {
                write!(f, " {}", param.node)?;
            }
            write!(f, " {{")?;
            for (i, (field, ty)) in fields.iter().enumerate() {
                write!(
                    f,
                    "{}{}: {}",
                    if i == 0 { " " } else { ", " },
                    field.node,
                    ty.node
                )?;
            }
            writeln!(f, " }}")
        }
    }
}

// prec: 0 = top level, 1 = operand of an operator, 2 = call argument
fn expr(f: &mut Formatter<'_>, e: &SourceExpr, prec: u8) -> fmt::Result {
    match e {
        SourceExpr::Lit(l) => write!(f, "{l}"),
        SourceExpr::Ident(name) => write!(f, "{name}"),
        SourceExpr::List { elements } => {
            write!(f, "[")?;
            for (i, x) in elements.iter().enumerate() {
                if i > 0 {
                    write!(f, ", ")?;
                }
                expr(f, &x.node, 0)?;
            }
            write!(f, "]")
        }
        SourceExpr::StructLit { path, fields } => {
            write_path(f, path)?;
            write!(f, " {{")?;
            for (i, (field, value)) in fields.iter().enumerate() {
                write!(f, "{}{}: ", if i == 0 { " " } else { ", " }, field.node)?;
                expr(f, &value.node, 0)?;
            }
            write!(f, " }}")
        }
        SourceExpr::Unary { op, expr: inner } => {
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
        SourceExpr::Binary { left, op, right } => {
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
        SourceExpr::Call { .. } => {
            let mut args = Vec::new();
            let mut cur = e;
            while let SourceExpr::Call { function, arg } = cur {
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
        SourceExpr::If {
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
        SourceExpr::Lambda { pattern, body } => {
            let paren = prec >= 1;
            if paren {
                write!(f, "(")?;
            }
            pat(f, &pattern.node, true)?;
            write!(f, " -> ")?;
            expr(f, &body.node, 0)?;
            if paren {
                write!(f, ")")?;
            }
            Ok(())
        }
        SourceExpr::Block { stmts, result } => {
            writeln!(f, "{{")?;
            for st in stmts {
                stmt(f, &st.node, 1)?;
            }
            write!(f, "  ")?;
            expr(f, &result.node, 0)?;
            writeln!(f)?;
            write!(f, "}}")
        }
        SourceExpr::Path { path } => write_path(f, path),
    }
}

fn pat(f: &mut Formatter<'_>, p: &SourcePat, atom: bool) -> fmt::Result {
    match p {
        SourcePat::Any => write!(f, "_"),
        SourcePat::EmptyList => write!(f, "[]"),
        SourcePat::Lit(l) => write!(f, "{l}"),
        SourcePat::Param(name) => write!(f, "{name}"),
        SourcePat::Ctor { path } => write_path(f, path),
        SourcePat::Cons { x, xs } => {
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
        SourcePat::Group { patterns } => {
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

impl Display for Pretty<'_, SourceStmt> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        stmt(f, self.0, 0)
    }
}

impl Display for Pretty<'_, SourceExpr> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        expr(f, self.0, 0)
    }
}
