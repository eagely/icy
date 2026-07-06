use super::{Located, Token, TypedExpr, located::LocatedExt};

#[derive(Debug)]
pub enum TypedStmt {
    FunctionDeclaration {
        name: Located<Token>,
        types: Vec<Located<Token>>,
    },
    FunctionDefinition {
        name: Located<Token>,
        parameter: Located<Token>,
        body: Located<TypedExpr>,
    },
    Expr {
        expr: Located<TypedExpr>,
    },
    Procedure {
        name: Located<Token>,
        stmts: Vec<Located<Self>>,
    },
    Use {
        path: Vec<Located<Token>>,
    },
    VariableDefinition {
        name: Located<Token>,
        body: Located<TypedExpr>,
    },
}

impl LocatedExt<Self> for TypedStmt {
    fn at(self, loc: std::rc::Rc<super::Loc>) -> super::Located<Self> {
        Located { node: self, loc }
    }
}
