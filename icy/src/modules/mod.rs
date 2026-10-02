use crate::{
    checker::{self, Scheme},
    cir,
    codegen::{self, compile_to_executable},
    diagnostics::{ErrorKind, Result, UnwrapOrIce as _},
    err, error, lexer,
    model::{Loc, Located},
    monomorphizer::{self, MonoStmt},
    parser::{self, UnresolvedStmt},
    resolver::{self, SymbolId},
};
use index_vec::IndexVec;
use inkwell::context::Context;
use std::{
    collections::{HashMap, HashSet},
    fs::{canonicalize, read_to_string},
    path::{Path, PathBuf},
    rc::Rc,
};

pub struct Modules {
    ty_exports: HashMap<Rc<Path>, Rc<HashMap<String, Scheme>>>,
    in_progress: HashSet<Rc<Path>>,
    symbols: IndexVec<SymbolId, Located<String>>,
    program: Vec<Located<MonoStmt>>,
}

#[derive(Debug)]
pub struct ModuleResult {
    ty_exports: Rc<HashMap<String, Scheme>>,
}

impl Modules {
    pub fn new() -> Self {
        Self {
            ty_exports: HashMap::new(),
            in_progress: HashSet::new(),
            symbols: IndexVec::new(),
            program: Vec::new(),
        }
    }

    pub fn compile(mut self, entry: Rc<Path>, out_dir: &Path) -> Result<PathBuf> {
        self.load(entry.clone(), Loc::zero())?;

        let llvm_ctx = Context::create();
        let module = codegen::codegen(&llvm_ctx, "icy_module", &self.symbols, self.program)?;

        module.verify().unwrap_or_ice(
            Loc::zero(),
            "LLVM module failed verification, codegen emitted invalid IR",
        );
        std::fs::create_dir_all(out_dir).map_err(|e| {
            error!(
                ErrorKind::IoError,
                Loc::zero(),
                format!("Could not create output directory: {e}")
            )
        })?;
        let out_path = out_dir.join(entry.file_stem().unwrap_or_default());
        compile_to_executable(&module, &out_path)?;
        Ok(out_path)
    }

    fn resolve(base: &Path, path: &Path, loc: Loc) -> Result<Rc<Path>> {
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

    pub fn load(&mut self, path: Rc<Path>, loc: Loc) -> Result<ModuleResult> {
        let cwd = std::env::current_dir().map_err(|e| {
            error!(
                ErrorKind::ModuleReadError,
                loc,
                format!("Could not determine current directory: {e}"),
            )
        })?;
        let canonical_entry = Self::resolve(&cwd, &path, loc)?;

        self.load_canonical(canonical_entry, loc)
    }

    fn load_canonical(&mut self, path: Rc<Path>, loc: Loc) -> Result<ModuleResult> {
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

        let source = read_to_string(&path).map_err(|e| {
            error!(
                ErrorKind::ModuleReadError,
                loc,
                format!("Could not read file {path:?}: {e}"),
            )
        })?;

        let base: &Path = path
            .parent()
            .expect("successfully-read file path always has a parent directory");
        let tokens = lexer::lex(&source)?;
        let mut stmts = parser::parse(tokens)?;

        println!("AST:");
        stmts
            .iter()
            .for_each(|s| print!("{}", parser::Pretty(&s.node)));
        let mut ty_deps = HashMap::new();
        for stmt in &mut stmts {
            if let UnresolvedStmt::Use {
                path,
                name: _,
                public: _,
            } = &mut stmt.node
            {
                let canon = Self::resolve(base, &path.node, path.loc)?;
                let dep = self.load_canonical(canon.clone(), path.loc)?;
                ty_deps.insert(canon.clone(), dep.ty_exports);
                path.node = canon;
            }
        }

        let resolved = resolver::resolve(stmts, &mut self.symbols)?;

        println!();
        println!("Resolved AST:");
        resolved
            .ast
            .iter()
            .for_each(|s| print!("{}", resolver::Pretty(&s.node, &self.symbols)));
        let result = checker::check(resolved, &self.symbols, ty_deps);
        for w in &result.warnings {
            println!("{w}");
        }
        let stmts = result.stmts?;

        println!();
        println!("Checked AST:");
        stmts
            .iter()
            .for_each(|s| print!("{}", checker::Pretty(&s.node, &self.symbols)));
        let ty_exports = Rc::new(result.exports);

        let cir_stmts = cir::lower(stmts, &self.symbols);

        println!();
        println!("Core AST:");
        cir_stmts
            .iter()
            .for_each(|s| print!("{}", cir::Pretty(&s.node, &self.symbols)));

        let mono_stmts = monomorphizer::monomorphize(cir_stmts, &self.symbols);

        println!();
        println!("Mono AST:");
        mono_stmts
            .iter()
            .for_each(|s| print!("{}", monomorphizer::Pretty(&s.node, &self.symbols)));

        self.in_progress.remove(&path);
        self.program.extend(mono_stmts);
        self.ty_exports.insert(path, ty_exports.clone());

        Ok(ModuleResult { ty_exports })
    }
}
