use crate::{
    model::Pat,
    resolver::{ResolvedExpr, ResolvedFunction, ResolvedStmt, Signature, SymbolId, Symbols},
};
use std::fmt::{self, Display, Formatter};

pub struct Pretty<'a, T>(pub &'a T, pub &'a Symbols);

fn sym(f: &mut Formatter<'_>, s: &Symbols, id: SymbolId) -> fmt::Result {
    write!(f, "{}#{}", s[id].node, id.index())
}

fn signature(f: &mut Formatter<'_>, s: &Symbols, sig: &Signature) -> fmt::Result {
    for p in &sig.params {
        write!(f, "{} -> ", p.node.display(s))?;
    }
    write!(f, "{}", sig.ret.node.display(s))
}

fn stmt(f: &mut Formatter<'_>, s: &Symbols, st: &ResolvedStmt, depth: usize) -> fmt::Result {
    let pad = "  ".repeat(depth);
    match st {
        ResolvedStmt::Expr(e) => {
            write!(f, "{pad}")?;
            expr(f, s, e, 0)?;
            writeln!(f)
        }
        ResolvedStmt::Impure(stmts) => {
            writeln!(f, "{pad}impure {{")?;
            for inner in stmts {
                stmt(f, s, &inner.node, depth + 1)?;
            }
            writeln!(f, "{pad}}}")
        }
        ResolvedStmt::Function(ResolvedFunction {
            sym: id,
            declared,
            clauses,
        }) => {
            if let Some(d) = declared {
                write!(f, "{pad}")?;
                sym(f, s, *id)?;
                write!(f, " : ")?;
                signature(f, s, &d.node)?;
                writeln!(f)?;
            }
            for c in clauses {
                write!(f, "{pad}")?;
                sym(f, s, *id)?;
                for p in &c.patterns {
                    write!(f, " ")?;
                    pat(f, s, &p.node, true)?;
                }
                write!(f, " = ")?;
                expr(f, s, &c.body.node, 0)?;
                writeln!(f)?;
            }
            Ok(())
        }
        ResolvedStmt::Enum {
            name,
            params,
            items,
        } => {
            write!(f, "{pad}enum ")?;
            sym(f, s, *name)?;
            for _ in params {
                write!(f, " 't")?;
            }
            write!(f, " {{")?;
            for (i, item) in items.iter().enumerate() {
                write!(f, "{}", if i == 0 { " " } else { ", " })?;
                sym(f, s, *item)?;
            }
            writeln!(f, " }}")
        }
        ResolvedStmt::Struct {
            name,
            params,
            fields,
        } => {
            write!(f, "{pad}struct ")?;
            sym(f, s, *name)?;
            for _ in params {
                write!(f, " 't")?;
            }
            write!(f, " {{")?;
            for (i, (field, ty)) in fields.iter().enumerate() {
                write!(f, "{}", if i == 0 { " " } else { ", " })?;
                sym(f, s, *field)?;
                write!(f, ": {}", ty.node.display(s))?;
            }
            writeln!(f, " }}")
        }
    }
}

// prec: 0 = top level, 1 = operand of an operator, 2 = call argument
fn expr(f: &mut Formatter<'_>, s: &Symbols, e: &ResolvedExpr, prec: u8) -> fmt::Result {
    match e {
        ResolvedExpr::Lit(l) => write!(f, "{l}"),
        ResolvedExpr::Ident(id) => sym(f, s, *id),
        ResolvedExpr::List { elements } => {
            write!(f, "[")?;
            for (i, x) in elements.iter().enumerate() {
                if i > 0 {
                    write!(f, ", ")?;
                }
                expr(f, s, &x.node, 0)?;
            }
            write!(f, "]")
        }
        ResolvedExpr::Unary { op, expr: inner } => {
            let paren = prec >= 2;
            if paren {
                write!(f, "(")?;
            }
            write!(f, "{}", op.node)?;
            expr(f, s, &inner.node, 2)?;
            if paren {
                write!(f, ")")?;
            }
            Ok(())
        }
        ResolvedExpr::Binary { left, op, right } => {
            let paren = prec >= 1;
            if paren {
                write!(f, "(")?;
            }
            expr(f, s, &left.node, 1)?;
            write!(f, " {} ", op.node)?;
            expr(f, s, &right.node, 1)?;
            if paren {
                write!(f, ")")?;
            }
            Ok(())
        }
        ResolvedExpr::Call { .. } => {
            let mut args = Vec::new();
            let mut cur = e;
            while let ResolvedExpr::Call { function, arg } = cur {
                args.push(&arg.node);
                cur = &function.node;
            }
            let paren = prec >= 2;
            if paren {
                write!(f, "(")?;
            }
            expr(f, s, cur, 2)?;
            for a in args.iter().rev() {
                write!(f, " ")?;
                expr(f, s, a, 2)?;
            }
            if paren {
                write!(f, ")")?;
            }
            Ok(())
        }
        ResolvedExpr::If {
            branches,
            otherwise,
        } => {
            let paren = prec >= 1;
            if paren {
                write!(f, "(")?;
            }
            for (i, (c, b)) in branches.iter().enumerate() {
                write!(f, "{} ", if i == 0 { "if" } else { " elif" })?;
                expr(f, s, &c.node, 0)?;
                write!(f, " then ")?;
                expr(f, s, &b.node, 0)?;
            }
            write!(f, " else ")?;
            expr(f, s, &otherwise.node, 0)?;
            if paren {
                write!(f, ")")?;
            }
            Ok(())
        }
        ResolvedExpr::Lambda { pattern, body } => {
            let paren = prec >= 1;
            if paren {
                write!(f, "(")?;
            }
            pat(f, s, &pattern.node, true)?;
            write!(f, " -> ")?;
            expr(f, s, &body.node, 0)?;
            if paren {
                write!(f, ")")?;
            }
            Ok(())
        }
        ResolvedExpr::Block { stmts, result } => {
            writeln!(f, "{{")?;
            for st in stmts {
                stmt(f, s, &st.node, 1)?;
            }
            write!(f, "  ")?;
            expr(f, s, &result.node, 0)?;
            writeln!(f)?;
            write!(f, "}}")
        }
        ResolvedExpr::Ctor { owner, variant, .. } => {
            sym(f, s, *owner)?;
            write!(f, ".")?;
            sym(f, s, *variant)
        }
        ResolvedExpr::StructLit { owner, fields } => {
            sym(f, s, *owner)?;
            write!(f, " {{")?;
            for (i, (field, value)) in fields.iter().enumerate() {
                write!(f, "{}{}: ", if i == 0 { " " } else { ", " }, field.node)?;
                expr(f, s, &value.node, 0)?;
            }
            write!(f, " }}")
        }
        ResolvedExpr::Field { object, field } => {
            expr(f, s, &object.node, 2)?;
            write!(f, ".{}", field.node)
        }
    }
}

fn pat(f: &mut Formatter<'_>, s: &Symbols, p: &Pat, atom: bool) -> fmt::Result {
    match p {
        Pat::Any => write!(f, "_"),
        Pat::EmptyList => write!(f, "[]"),
        Pat::Lit(l) => write!(f, "{l}"),
        Pat::Param(id) => sym(f, s, *id),
        Pat::Ctor { owner, variant, .. } => {
            sym(f, s, *owner)?;
            write!(f, ".")?;
            sym(f, s, *variant)
        }
        Pat::Cons { x, xs } => {
            if atom {
                write!(f, "(")?;
            }
            write!(f, "cons ")?;
            pat(f, s, &x.node, true)?;
            write!(f, " ")?;
            pat(f, s, &xs.node, true)?;
            if atom {
                write!(f, ")")?;
            }
            Ok(())
        }
        Pat::Group { patterns } => {
            if atom {
                write!(f, "(")?;
            }
            for (i, q) in patterns.iter().enumerate() {
                if i > 0 {
                    write!(f, " | ")?;
                }
                pat(f, s, &q.node, true)?;
            }
            if atom {
                write!(f, ")")?;
            }
            Ok(())
        }
    }
}

impl Display for Pretty<'_, ResolvedStmt> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        stmt(f, self.1, self.0, 0)
    }
}

impl Display for Pretty<'_, ResolvedExpr> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        expr(f, self.1, self.0, 0)
    }
}
