use std::{
    collections::{HashMap, HashSet},
    fs::{canonicalize, read_to_string},
    path::Path,
    rc::Rc,
};

use crate::{
    checker::{Checker, InferCtx, Scheme, TyEnv},
    diagnostics::{Error, ErrorKind, Result},
    err,
    interpreter::{Interpreter, env::EnvBuilder},
    lexer::Lexer,
    model::{Loc, Stmt, Value},
    parser::Parser,
};

pub struct Modules {
    runtime_exports: HashMap<Rc<Path>, Rc<HashMap<String, Value>>>,
    ty_exports: HashMap<Rc<Path>, Rc<HashMap<String, Scheme>>>,
    in_progress: HashSet<Rc<Path>>,
}

#[derive(Debug)]
pub struct ModuleResult {
    runtime_exports: Rc<HashMap<String, Value>>,
    ty_exports: Rc<HashMap<String, Scheme>>,
}

impl Modules {
    pub fn new() -> Self {
        Self {
            runtime_exports: HashMap::new(),
            ty_exports: HashMap::new(),
            in_progress: HashSet::new(),
        }
    }

    fn resolve(base: &Path, path: &Path, loc: Rc<Loc>) -> Result<Rc<Path>> {
        let path = if path.is_absolute() {
            path
        } else {
            &base.join(path)
        };

        match canonicalize(path) {
            Ok(path) => Ok(Rc::from(path.as_path())),
            Err(e) => err!(
                ErrorKind::ModuleNotFound,
                loc,
                format!("Could not resolve file {path:?}: {e}")
            ),
        }
    }

    pub fn load(&mut self, path: Rc<Path>, loc: Rc<Loc>) -> Result<ModuleResult> {
        let cwd = std::env::current_dir().map_err(|e| {
            Error::with_help(
                ErrorKind::ModuleReadError,
                loc.clone(),
                format!("Could not determine current directory: {e}"),
            )
        })?;
        let canonical_entry = Self::resolve(&cwd, &path, loc.clone())?;

        self.load_canonical(canonical_entry, loc)
    }

    fn load_canonical(&mut self, path: Rc<Path>, loc: Rc<Loc>) -> Result<ModuleResult> {
        if let (Some(runtime_exports), Some(ty_exports)) =
            (self.runtime_exports.get(&path), self.ty_exports.get(&path))
        {
            return Ok(ModuleResult {
                runtime_exports: runtime_exports.clone(),
                ty_exports: ty_exports.clone(),
            });
        }

        if !self.in_progress.insert(path.clone()) {
            return err!(
                ErrorKind::CircularImport,
                loc,
                format!("Circular import detected: {path:?}")
            );
        }

        let source = read_to_string(&path).map_err(|_| {
            Error::with_help(
                ErrorKind::ModuleReadError,
                loc,
                format!("Could not read file: {path:?}"),
            )
        })?;

        let base: &Path = path
            .parent()
            .expect("successfully-read file path always has a parent directory");
        let mut lexer = Lexer::new();
        let tokens = lexer.lex(&source)?;
        let mut parser = Parser::new();
        let mut ast = parser.parse(tokens)?;

        let mut runtime_deps = HashMap::new();
        let mut ty_deps = HashMap::new();
        for stmt in &mut ast {
            if let Stmt::Use {
                path,
                name: _,
                public: _,
            } = &mut stmt.node
            {
                let canon = Self::resolve(&base, &path.node, path.loc.clone())?;
                let dep = self.load_canonical(canon.clone(), path.loc.clone())?;
                runtime_deps.insert(canon.clone(), dep.runtime_exports);
                ty_deps.insert(canon.clone(), dep.ty_exports);
                path.node = canon;
            }
        }

        let mut ctx = InferCtx::new();
        let mut checker = Checker::new(TyEnv::root(&mut ctx), ctx, ty_deps);
        let result = checker.check(ast);
        for w in &result.warnings {
            println!("{w}");
        }
        let ast = result.stmts?;
        let ty_exports = Rc::new(result.exports);

        let env = EnvBuilder::root().build();
        let mut interpreter = Interpreter::new(env.clone(), runtime_deps);
        let result = interpreter.interpret(ast)?;
        for w in &result.warnings {
            println!("{w}");
        }
        let runtime_exports = Rc::new(result.exports);

        self.in_progress.remove(&path);
        self.runtime_exports
            .insert(path.clone(), runtime_exports.clone());
        self.ty_exports.insert(path, ty_exports.clone());
        Ok(ModuleResult {
            runtime_exports,
            ty_exports,
        })
    }
}
