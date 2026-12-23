use crate::{
    cir::{CirExpr, CirExprKind, CirFunction, CirStmt},
    resolver::{SymbolId, Symbols},
};
use std::fmt::{self, Display, Formatter};

pub struct Pretty<'a, T>(pub &'a T, pub &'a Symbols);

fn write_sym(f: &mut Formatter<'_>, syms: &Symbols, id: SymbolId) -> fmt::Result {
    write!(f, "{}#{}", syms[id].node, id.index())
}

fn write_stmt(f: &mut Formatter<'_>, syms: &Symbols, stmt: &CirStmt, depth: usize) -> fmt::Result {
    let pad = "  ".repeat(depth);
    match stmt {
        CirStmt::Expr(expr) => {
            write!(f, "{pad}")?;
            write_expr(f, syms, expr, depth, 0)?;
            writeln!(f)
        }
        CirStmt::Block(stmts) => {
            writeln!(f, "{pad}impure {{")?;
            for inner in stmts {
                write_stmt(f, syms, &inner.node, depth + 1)?;
            }
            writeln!(f, "{pad}}}")
        }
        CirStmt::Function(CirFunction { sym, sig, body }) => {
            write!(f, "{pad}")?;
            write_sym(f, syms, *sym)?;
            write!(f, " :")?;
            for param in &sig.params {
                write!(f, " {} ->", param.display(syms))?;
            }
            writeln!(f, " {}", sig.ret.display(syms))?;

            write!(f, "{pad}")?;
            write_sym(f, syms, *sym)?;
            write!(f, " = ")?;
            write_expr(f, syms, &body.node, depth, 0)?;
            writeln!(f)
        }
    }
}

fn write_expr(
    f: &mut Formatter<'_>,
    syms: &Symbols,
    expr: &CirExpr,
    depth: usize,
    nesting: usize,
) -> fmt::Result {
    let paren = nesting > 0;
    if paren {
        write!(f, "(")?;
    }

    match &expr.kind {
        CirExprKind::Lit(lit) => write!(f, "{lit}")?,
        CirExprKind::Ident(sym) => write_sym(f, syms, *sym)?,
        CirExprKind::Param(index) => write!(f, "param{index}")?,
        CirExprKind::List { elements } => {
            write!(f, "[")?;
            for (i, element) in elements.iter().enumerate() {
                if i > 0 {
                    write!(f, ", ")?;
                }
                write_expr(f, syms, &element.node, depth, 0)?;
            }
            write!(f, "]")?;
        }
        CirExprKind::StructLit { fields } => {
            write!(f, "{} {{", expr.ty.display(syms))?;
            for (i, field) in fields.iter().enumerate() {
                write!(f, "{}", if i == 0 { " " } else { ", " })?;
                write_expr(f, syms, &field.node, depth, 0)?;
            }
            write!(f, " }}")?;
        }
        CirExprKind::Ctor { tag } => write!(f, "ctor#{tag}")?,
        CirExprKind::Field { object, index } => {
            write_expr(f, syms, &object.node, depth, 1)?;
            write!(f, ".#{index}")?;
        }
        CirExprKind::Block { stmts, result } => {
            writeln!(f, "{{")?;
            for stmt in stmts {
                write_stmt(f, syms, &stmt.node, depth + 1)?;
            }
            write!(f, "{}  ", "  ".repeat(depth))?;
            write_expr(f, syms, &result.node, depth + 1, 0)?;
            writeln!(f)?;
            write!(f, "{}}}", "  ".repeat(depth))?;
        }
        CirExprKind::Unary { op, expr: inner } => {
            write!(f, "{op}")?;
            write_expr(f, syms, &inner.node, depth, 1)?;
        }
        CirExprKind::Binary { left, op, right } => {
            write_expr(f, syms, &left.node, depth, 1)?;
            write!(f, " {op} ")?;
            write_expr(f, syms, &right.node, depth, 1)?;
        }
        CirExprKind::Call { function, args } => {
            write_expr(f, syms, &function.node, depth, 1)?;
            for arg in args {
                write!(f, " ")?;
                write_expr(f, syms, &arg.node, depth, 1)?;
            }
        }
        CirExprKind::If {
            branches,
            otherwise,
        } => {
            for (i, (condition, body)) in branches.iter().enumerate() {
                write!(f, "{}", if i == 0 { "if " } else { " elif " })?;
                write_expr(f, syms, &condition.node, depth, 0)?;
                write!(f, " then ")?;
                write_expr(f, syms, &body.node, depth, 0)?;
            }
            write!(f, " else ")?;
            write_expr(f, syms, &otherwise.node, depth, 0)?;
        }
        CirExprKind::ExhaustiveMatch { branches } => {
            let pad = "  ".repeat(depth + 1);
            write!(f, "match")?;
            for (condition, body) in branches {
                write!(f, "\n{pad}| ")?;
                write_expr(f, syms, &condition.node, depth + 1, 0)?;
                write!(f, " => ")?;
                write_expr(f, syms, &body.node, depth + 1, 0)?;
            }
        }
        CirExprKind::LetIn {
            let_sym,
            let_value,
            in_body,
        } => {
            write!(f, "let ")?;
            write_sym(f, syms, *let_sym)?;
            write!(f, " = ")?;
            write_expr(f, syms, &let_value.node, depth, 0)?;
            write!(f, " in ")?;
            write_expr(f, syms, &in_body.node, depth, 0)?;
        }
        CirExprKind::IsNil(inner) => {
            write!(f, "isnil ")?;
            write_expr(f, syms, &inner.node, depth, 1)?;
        }
        CirExprKind::Head(inner) => {
            write!(f, "head ")?;
            write_expr(f, syms, &inner.node, depth, 1)?;
        }
        CirExprKind::Tail(inner) => {
            write!(f, "tail ")?;
            write_expr(f, syms, &inner.node, depth, 1)?;
        }
        CirExprKind::IsTag { expr: inner, tag } => {
            write!(f, "istag#{tag} ")?;
            write_expr(f, syms, &inner.node, depth, 1)?;
        }
        CirExprKind::Lambda { body, .. } => {
            write!(f, "\\_ -> ")?;
            write_expr(f, syms, &body.node, depth, 0)?;
        }
        CirExprKind::Cons { head, tail } => {
            write!(f, "cons ")?;
            write_expr(f, syms, &head.node, depth, 1)?;
            write!(f, " ")?;
            write_expr(f, syms, &tail.node, depth, 1)?;
        }
        CirExprKind::Print { value, newline } => {
            write!(f, "{} ", if *newline { "println" } else { "print" })?;
            write_expr(f, syms, &value.node, depth, 1)?;
        }
        CirExprKind::Readln => write!(f, "readln")?,
        CirExprKind::Readfile(path) => {
            write!(f, "readfile ")?;
            write_expr(f, syms, &path.node, depth, 1)?;
        }
        CirExprKind::Sleep { seconds } => {
            write!(f, "sleep(")?;
            write_expr(f, syms, &seconds.node, depth, 1)?;
            write!(f, ")")?;
        }
        CirExprKind::Exit(code) => {
            write!(f, "exit ")?;
            write_expr(f, syms, &code.node, depth, 1)?;
        }
        CirExprKind::Len(value) => {
            write!(f, "strlen ")?;
            write_expr(f, syms, &value.node, depth, 1)?;
        }
        CirExprKind::Slice { value, start, end } => {
            write!(f, "strslice ")?;
            write_expr(f, syms, &value.node, depth, 1)?;
            write!(f, " ")?;
            write_expr(f, syms, &start.node, depth, 1)?;
            write!(f, " ")?;
            write_expr(f, syms, &end.node, depth, 1)?;
        }
        CirExprKind::Split { value, delim } => {
            write!(f, "split ")?;
            write_expr(f, syms, &value.node, depth, 1)?;
            write!(f, " ")?;
            write_expr(f, syms, &delim.node, depth, 1)?;
        }
        CirExprKind::StrToInt(value) => {
            write!(f, "str_to_int ")?;
            write_expr(f, syms, &value.node, depth, 1)?;
        }
        CirExprKind::IntToStr(value) => {
            write!(f, "int_to_str ")?;
            write_expr(f, syms, &value.node, depth, 1)?;
        }
    }

    write!(f, " : {}", expr.ty.display(syms))?;
    if paren {
        write!(f, ")")?;
    }
    Ok(())
}

impl Display for Pretty<'_, CirStmt> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write_stmt(f, self.1, self.0, 0)
    }
}

impl Display for Pretty<'_, CirExpr> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write_expr(f, self.1, self.0, 0, 0)
    }
}
