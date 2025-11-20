use super::{Expression, Located, Token, located::LocatedExt};

#[derive(Debug)]
pub enum Statement {
    FunctionDeclaration {
        name: Located<Token>,
        types: Vec<Located<Token>>,
    },
    FunctionDefinition {
        name: Located<Token>,
        parameter: Located<Token>,
        body: Located<Expression>,
    },
    Expression {
        expression: Located<Expression>,
    },
    Procedure {
        name: Located<Token>,
        statements: Vec<Located<Statement>>,
    },
    Use {
        path: Vec<Located<Token>>,
    },
    VariableDefinition {
        name: Located<Token>,
        body: Located<Expression>,
    },
}

impl LocatedExt<Self> for Statement {
    fn at(self, location: std::rc::Rc<super::Location>) -> super::Located<Self> {
        Located {
            node: self,
            location,
        }
    }
}
