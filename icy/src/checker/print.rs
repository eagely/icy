use crate::{
    checker::{TypedExpr, TypedExprKind, TypedFunction, TypedStmt},
    model::Pat,
    resolver::{SymbolId, Symbols},
};
use std::fmt::{self, Display, Formatter};

pub struct Pretty<'a, T>(pub &'a T, pub &'a Symbols);

fn write_sym(f: &mut Formatter<'_>, syms: &Symbols, id: SymbolId) -> fmt::Result {
    write!(f, "{}#{}", syms[id].node, id.index())
}

fn write_stmt(
    f: &mut Formatter<'_>,
    syms: &Symbols,
    stmt: &TypedStmt,
    depth: usize,
) -> fmt::Result {
    let pad = "  ".repeat(depth);
    match stmt {
        TypedStmt::Expr(expr) => {
            write!(f, "{pad}")?;
            write_expr(f, syms, expr, 0)?;
            writeln!(f)
        }
        TypedStmt::Block(stmts) => {
            writeln!(f, "{pad}impure {{")?;
            for inner in stmts {
                write_stmt(f, syms, &inner.node, depth + 1)?;
            }
            writeln!(f, "{pad}}}")
        }
        TypedStmt::Function(TypedFunction { sym, clauses, ty }) => {
            write!(f, "{pad}")?;
            write_sym(f, syms, *sym)?;
            writeln!(f, " : {}", ty.display(syms))?;
            for clause in clauses {
                write!(f, "{pad}")?;
                write_sym(f, syms, *sym)?;
                for pattern in &clause.patterns {
                    write!(f, " ")?;
                    write_pat(f, syms, &pattern.node, true)?;
                }
                write!(f, " = ")?;
                write_expr(f, syms, &clause.body.node, 0)?;
                writeln!(f)?;
            }
            Ok(())
        }
    }
}

fn write_expr(
    f: &mut Formatter<'_>,
    syms: &Symbols,
    expr: &TypedExpr,
    depth: usize,
) -> fmt::Result {
    let paren = depth > 0;
    if paren {
        write!(f, "(")?;
    }

    match &expr.kind {
        TypedExprKind::Lit(lit) => write!(f, "{lit}")?,
        TypedExprKind::Ident(sym) => write_sym(f, syms, *sym)?,
        TypedExprKind::List { elements } => {
            write!(f, "[")?;
            for (i, element) in elements.iter().enumerate() {
                if i > 0 {
                    write!(f, ", ")?;
                }
                write_expr(f, syms, &element.node, 0)?;
            }
            write!(f, "]")?;
        }
        TypedExprKind::StructLit { fields } => {
            write!(f, "{} {{", expr.ty.display(syms))?;
            for (i, field) in fields.iter().enumerate() {
                write!(f, "{}", if i == 0 { " " } else { ", " })?;
                write_expr(f, syms, &field.node, 0)?;
            }
            write!(f, " }}")?;
        }
        TypedExprKind::Ctor { tag } => write!(f, "ctor#{tag}")?,
        TypedExprKind::Field { object, index } => {
            write_expr(f, syms, &object.node, 1)?;
            write!(f, ".#{index}")?;
        }
        TypedExprKind::Unary { op, expr: inner } => {
            write!(f, "{op}")?;
            write_expr(f, syms, &inner.node, 1)?;
        }
        TypedExprKind::Binary { left, op, right } => {
            write_expr(f, syms, &left.node, 1)?;
            write!(f, " {op} ")?;
            write_expr(f, syms, &right.node, 1)?;
        }
        TypedExprKind::Call { .. } => {
            // flatten the curried calls: ((f a) b) -> f a b
            let mut args = Vec::new();
            let mut callee = expr;
            while let TypedExprKind::Call { function, arg } = &callee.kind {
                args.push(&arg.node);
                callee = &function.node;
            }
            write_expr(f, syms, callee, 1)?;
            for arg in args.iter().rev() {
                write!(f, " ")?;
                write_expr(f, syms, arg, 1)?;
            }
        }
        TypedExprKind::If {
            branches,
            otherwise,
        } => {
            for (i, (condition, body)) in branches.iter().enumerate() {
                write!(f, "{}", if i == 0 { "if " } else { " elif " })?;
                write_expr(f, syms, &condition.node, 0)?;
                write!(f, " then ")?;
                write_expr(f, syms, &body.node, 0)?;
            }
            write!(f, " else ")?;
            write_expr(f, syms, &otherwise.node, 0)?;
        }
        TypedExprKind::Lambda { pattern, body } => {
            write_pat(f, syms, &pattern.node, true)?;
            write!(f, " $ ")?;
            write_expr(f, syms, &body.node, 0)?;
        }
        TypedExprKind::Block { stmts, result } => {
            writeln!(f, "{{")?;
            for stmt in stmts {
                write_stmt(f, syms, &stmt.node, 1)?;
            }
            write!(f, "  ")?;
            write_expr(f, syms, &result.node, 0)?;
            writeln!(f)?;
            write!(f, "}}")?;
        }
        TypedExprKind::Path { module, item } => {
            write!(f, "{}.{}", module.display(), item.node)?;
        }
    }

    write!(f, " : {}", expr.ty.display(syms))?;
    if paren {
        write!(f, ")")?;
    }
    Ok(())
}

fn write_pat(f: &mut Formatter<'_>, syms: &Symbols, pat: &Pat, atom: bool) -> fmt::Result {
    match pat {
        Pat::Any => write!(f, "_"),
        Pat::EmptyList => write!(f, "[]"),
        Pat::Lit(lit) => write!(f, "{lit}"),
        Pat::Param(sym) => write_sym(f, syms, *sym),
        Pat::Ctor { owner, variant, .. } => {
            write_sym(f, syms, *owner)?;
            write!(f, ".")?;
            write_sym(f, syms, *variant)
        }
        Pat::Cons { x, xs } => {
            if atom {
                write!(f, "(")?;
            }
            write!(f, "cons ")?;
            write_pat(f, syms, &x.node, true)?;
            write!(f, " ")?;
            write_pat(f, syms, &xs.node, true)?;
            if atom {
                write!(f, ")")?;
            }
            Ok(())
        }
        Pat::Group { patterns } => {
            if atom {
                write!(f, "(")?;
            }
            for (i, pattern) in patterns.iter().enumerate() {
                if i > 0 {
                    write!(f, " | ")?;
                }
                write_pat(f, syms, &pattern.node, true)?;
            }
            if atom {
                write!(f, ")")?;
            }
            Ok(())
        }
    }
}

impl Display for Pretty<'_, TypedStmt> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write_stmt(f, self.1, self.0, 0)
    }
}

impl Display for Pretty<'_, TypedExpr> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write_expr(f, self.1, self.0, 0)
    }
}
