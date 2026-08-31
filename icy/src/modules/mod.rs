use std::{
    collections::{HashMap, HashSet},
    fs::{canonicalize, read_to_string},
    path::{Path, PathBuf},
    rc::Rc,
};

use inkwell::context::Context;

use crate::{
    checker::{self, Scheme},
    codegen::{Codegen, emit::compile_to_executable},
    diagnostics::{ErrorKind, Result},
    err, error,
    lexer::{self},
    model::{Loc, Located, Stmt, typed_stmt::TypedStmt},
    monomorphizer,
    parser::{self},
};

pub struct Modules {
    ty_exports: HashMap<Rc<Path>, Rc<HashMap<String, Scheme>>>,
    name_exports: HashMap<Rc<Path>, Rc<HashMap<String, String>>>,
    in_progress: HashSet<Rc<Path>>,
    compiled: HashSet<Rc<Path>>,
    program: Vec<Located<TypedStmt>>,
}

#[derive(Debug)]
pub struct ModuleResult {
    ty_exports: Rc<HashMap<String, Scheme>>,
}

impl Modules {
    pub fn new() -> Self {
        Self {
            ty_exports: HashMap::new(),
            name_exports: HashMap::new(),
            in_progress: HashSet::new(),
            compiled: HashSet::new(),
            program: Vec::new(),
        }
    }

    pub fn compile(mut self, entry: Rc<Path>, out_dir: &Path) -> Result<PathBuf> {
        self.load(entry.clone(), Rc::new(Loc { row: 0, col: 0 }))?;

        let program = monomorphizer::monomorphize(self.program);

        let llvm_ctx = Context::create();
        let mut cg = Codegen::new(&llvm_ctx, "icy_module");
        cg.codegen(&program)?;
        let module = cg.finish()?;

        module.verify().map_err(|e| {
            error!(
                ErrorKind::BuilderError,
                Rc::new(Loc { row: 0, col: 0 }),
                format!("LLVM module invalid: {e}")
            )
        })?;

        std::fs::create_dir_all(out_dir).map_err(|e| {
            error!(
                ErrorKind::IoError,
                Rc::new(Loc { row: 0, col: 0 }),
                format!("Could not create output directory: {e}")
            )
        })?;
        let out_path = out_dir.join(entry.file_stem().unwrap_or_default());
        compile_to_executable(&module, &out_path)
            .map_err(|e| error!(ErrorKind::BuilderError, Rc::new(Loc { row: 0, col: 0 }), e))?;
        Ok(out_path)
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
            error!(
                ErrorKind::ModuleReadError,
                loc.clone(),
                format!("Could not determine current directory: {e}"),
            )
        })?;
        let canonical_entry = Self::resolve(&cwd, &path, loc.clone())?;

        self.load_canonical(canonical_entry, loc)
    }

    fn load_canonical(&mut self, path: Rc<Path>, loc: Rc<Loc>) -> Result<ModuleResult> {
        if let Some(ty_exports) = self.ty_exports.get(&path) {
            return Ok(ModuleResult {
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
            error!(
                ErrorKind::ModuleReadError,
                loc,
                format!("Could not read file: {path:?}"),
            )
        })?;

        let base: &Path = path
            .parent()
            .expect("successfully-read file path always has a parent directory");
        let tokens = lexer::lex(&source)?;
        let mut stmts = parser::parse(tokens)?;

        let mut ty_deps = HashMap::new();
        for stmt in &mut stmts {
            if let Stmt::Use {
                path,
                name: _,
                public: _,
            } = &mut stmt.node
            {
                let canon = Self::resolve(&base, &path.node, path.loc.clone())?;
                let dep = self.load_canonical(canon.clone(), path.loc.clone())?;
                ty_deps.insert(canon.clone(), dep.ty_exports);
                path.node = canon;
            }
        }

        let result = checker::check(stmts, ty_deps);
        dbg!(&result.stmts);
        for w in &result.warnings {
            println!("{w}");
        }
        let ast = result.stmts?;
        let ty_exports = Rc::new(result.exports);

        self.in_progress.remove(&path);
        if self.compiled.insert(path) {
            self.program.extend(ast);
        }
        Ok(ModuleResult { ty_exports })
    }
}
