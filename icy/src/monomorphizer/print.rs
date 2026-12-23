use crate::{
    monomorphizer::{LocalKey, MonoExpr, MonoExprKind, MonoFunction, MonoLocalFunction, MonoStmt},
    resolver::{SymbolId, Symbols},
};
use std::fmt::{self, Display, Formatter};

pub struct Pretty<'a, T>(pub &'a T, pub &'a Symbols);

fn write_sym(f: &mut Formatter<'_>, syms: &Symbols, id: SymbolId) -> fmt::Result {
    write!(f, "{}#{}", syms[id].node, id.index())
}

fn write_stmt(f: &mut Formatter<'_>, syms: &Symbols, stmt: &MonoStmt, depth: usize) -> fmt::Result {
    let pad = "  ".repeat(depth);
    match stmt {
        MonoStmt::Expr(expr) => {
            write!(f, "{pad}")?;
            write_expr(f, syms, expr, depth, 0)?;
            writeln!(f)
        }
        MonoStmt::Block(stmts) => {
            writeln!(f, "{pad}impure {{")?;
            for inner in stmts {
                write_stmt(f, syms, &inner.node, depth + 1)?;
            }
            writeln!(f, "{pad}}}")
        }
        MonoStmt::Function(MonoFunction { sym, sig, body }) => {
            write!(f, "{pad}")?;
            write_sym(f, syms, *sym)?;
            write!(f, " :")?;
            for param in &sig.params {
                write!(f, " {param} ->")?;
            }
            writeln!(f, " {}", sig.ret)?;

            write!(f, "{pad}")?;
            write_sym(f, syms, *sym)?;
            write!(f, " = ")?;
            write_expr(f, syms, &body.node, depth, 0)?;
            writeln!(f)
        }
        MonoStmt::LocalFunction(MonoLocalFunction {
            scope_instance,
            sym,
            instances,
        }) => {
            for (instance, inst) in instances.iter().enumerate() {
                write!(f, "{pad}")?;
                write_sym(f, syms, *sym)?;
                write!(f, " @ local{scope_instance}.{instance} :")?;
                for param in &inst.sig.params {
                    write!(f, " {param} ->")?;
                }
                writeln!(f, " {}", inst.sig.ret)?;

                write!(f, "{pad}")?;
                write_sym(f, syms, *sym)?;
                write!(f, " = ")?;
                write_expr(f, syms, &inst.body.node, depth, 0)?;
                writeln!(f)?;
            }
            Ok(())
        }
    }
}

fn write_local_key(f: &mut Formatter<'_>, syms: &Symbols, key: LocalKey) -> fmt::Result {
    write_sym(f, syms, key.sym)?;
    write!(f, "@local{}.{}", key.scope_instance, key.specialization)
}

fn write_expr(
    f: &mut Formatter<'_>,
    syms: &Symbols,
    expr: &MonoExpr,
    depth: usize,
    nesting: usize,
) -> fmt::Result {
    let paren = nesting > 0;
    if paren {
        write!(f, "(")?;
    }

    match &expr.kind {
        MonoExprKind::Lit(lit) => write!(f, "{lit}")?,
        MonoExprKind::Ident(sym) => write_sym(f, syms, *sym)?,
        MonoExprKind::Instance(instance) => {
            write_sym(f, syms, instance.sym)?;
            if let Some((last, init)) = instance.args.split_last() {
                write!(f, " @ [")?;
                for a in init {
                    write!(f, "{a} -> ")?;
                }
                write!(f, "{last}]")?;
            }
        }
        MonoExprKind::LocalRef(key) => {
            write_local_key(f, syms, *key)?;
        }
        MonoExprKind::Param(index) => write!(f, "param{index}")?,
        MonoExprKind::List { elements } => {
            write!(f, "[")?;
            for (i, element) in elements.iter().enumerate() {
                if i > 0 {
                    write!(f, ", ")?;
                }
                write_expr(f, syms, &element.node, depth, 0)?;
            }
            write!(f, "]")?;
        }
        MonoExprKind::StructLit { fields } => {
            write!(f, "{} {{", expr.ty)?;
            for (i, field) in fields.iter().enumerate() {
                write!(f, "{}", if i == 0 { " " } else { ", " })?;
                write_expr(f, syms, &field.node, depth, 0)?;
            }
            write!(f, " }}")?;
        }
        MonoExprKind::Ctor { tag } => write!(f, "ctor#{tag}")?,
        MonoExprKind::Field { object, index } => {
            write_expr(f, syms, &object.node, depth, 1)?;
            write!(f, ".#{index}")?;
        }
        MonoExprKind::Block { stmts, result } => {
            writeln!(f, "{{")?;
            for stmt in stmts {
                write_stmt(f, syms, &stmt.node, depth + 1)?;
            }
            write!(f, "{}  ", "  ".repeat(depth))?;
            write_expr(f, syms, &result.node, depth + 1, 0)?;
            writeln!(f)?;
            write!(f, "{}}}", "  ".repeat(depth))?;
        }
        MonoExprKind::Unary { op, expr: inner } => {
            write!(f, "{op}")?;
            write_expr(f, syms, &inner.node, depth, 1)?;
        }
        MonoExprKind::Binary { left, op, right } => {
            write_expr(f, syms, &left.node, depth, 1)?;
            write!(f, " {op} ")?;
            write_expr(f, syms, &right.node, depth, 1)?;
        }
        MonoExprKind::Call { function, args } => {
            write_expr(f, syms, &function.node, depth, 1)?;
            for arg in args {
                write!(f, " ")?;
                write_expr(f, syms, &arg.node, depth, 1)?;
            }
        }
        MonoExprKind::If {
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
        MonoExprKind::ExhaustiveMatch { branches } => {
            let pad = "  ".repeat(depth + 1);
            write!(f, "match")?;
            for (condition, body) in branches {
                write!(f, "\n{pad}| ")?;
                write_expr(f, syms, &condition.node, depth + 1, 0)?;
                write!(f, " => ")?;
                write_expr(f, syms, &body.node, depth + 1, 0)?;
            }
        }
        MonoExprKind::LetIn {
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
        MonoExprKind::IsNil(inner) => {
            write!(f, "isnil ")?;
            write_expr(f, syms, &inner.node, depth, 1)?;
        }
        MonoExprKind::Head(inner) => {
            write!(f, "head ")?;
            write_expr(f, syms, &inner.node, depth, 1)?;
        }
        MonoExprKind::Tail(inner) => {
            write!(f, "tail ")?;
            write_expr(f, syms, &inner.node, depth, 1)?;
        }
        MonoExprKind::IsTag { expr: inner, tag } => {
            write!(f, "istag#{tag} ")?;
            write_expr(f, syms, &inner.node, depth, 1)?;
        }
        MonoExprKind::Lambda { body, .. } => {
            write!(f, "\\_ -> ")?;
            write_expr(f, syms, &body.node, depth, 0)?;
        }
        MonoExprKind::Cons { head, tail } => {
            write!(f, "cons ")?;
            write_expr(f, syms, &head.node, depth, 1)?;
            write!(f, " ")?;
            write_expr(f, syms, &tail.node, depth, 1)?;
        }
        MonoExprKind::Print { value, newline } => {
            write!(f, "{} ", if *newline { "println" } else { "print" })?;
            write_expr(f, syms, &value.node, depth, 1)?;
        }
        MonoExprKind::Readln => write!(f, "readln")?,
        MonoExprKind::Readfile(path) => {
            write!(f, "readfile ")?;
            write_expr(f, syms, &path.node, depth, 1)?;
        }
        MonoExprKind::Sleep { seconds } => {
            write!(f, "sleep(")?;
            write_expr(f, syms, &seconds.node, depth, 1)?;
            write!(f, ")")?;
        }
        MonoExprKind::Exit(code) => {
            write!(f, "exit ")?;
            write_expr(f, syms, &code.node, depth, 1)?;
        }
        MonoExprKind::Len(value) => {
            write!(f, "strlen ")?;
            write_expr(f, syms, &value.node, depth, 1)?;
        }
        MonoExprKind::Slice { value, start, end } => {
            write!(f, "strslice ")?;
            write_expr(f, syms, &value.node, depth, 1)?;
            write!(f, " ")?;
            write_expr(f, syms, &start.node, depth, 1)?;
            write!(f, " ")?;
            write_expr(f, syms, &end.node, depth, 1)?;
        }
        MonoExprKind::Split { value, delim } => {
            write!(f, "split ")?;
            write_expr(f, syms, &value.node, depth, 1)?;
            write!(f, " ")?;
            write_expr(f, syms, &delim.node, depth, 1)?;
        }
        MonoExprKind::StrToInt(value) => {
            write!(f, "str_to_int ")?;
            write_expr(f, syms, &value.node, depth, 1)?;
        }
        MonoExprKind::IntToStr(value) => {
            write!(f, "int_to_str ")?;
            write_expr(f, syms, &value.node, depth, 1)?;
        }
    }

    write!(f, " : {}", expr.ty)?;
    if paren {
        write!(f, ")")?;
    }
    Ok(())
}

impl Display for Pretty<'_, MonoStmt> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write_stmt(f, self.1, self.0, 0)
    }
}

impl Display for Pretty<'_, MonoExpr> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write_expr(f, self.1, self.0, 0, 0)
    }
}
