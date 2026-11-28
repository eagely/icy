use crate::{
    checker::{self, Scheme},
    cir,
    codegen::{self, compile_to_executable},
    diagnostics::{ErrorKind, Result, UnwrapOrIce as _},
    err, error, lexer,
    model::{Loc, Located, Stage, TypeDefs},
    monomorphizer::{self, MonoStmt},
    parser::{self, SourceStmt},
    resolver::{self, SymbolId},
};
use inkwell::context::Context;
use oxc_index::IndexVec;
use std::{
    collections::{HashMap, HashSet},
    fmt::Write as _,
    fs::{canonicalize, read_to_string},
    path::{Path, PathBuf},
    rc::Rc,
};

pub struct Modules {
    type_exports: HashMap<PathBuf, Rc<HashMap<String, Scheme>>>,
    in_progress: HashSet<PathBuf>,
    symbols: IndexVec<SymbolId, Located<String>>,
    type_defs: TypeDefs,
    program: Vec<Located<MonoStmt>>,
    cwd: PathBuf,
    dump_mask: u8,
    quiet: bool,
}

#[derive(Debug)]
pub struct ModuleResult {
    type_exports: Rc<HashMap<String, Scheme>>,
}

impl Modules {
    pub fn new(dump_mask: u8, quiet: bool) -> Self {
        Self {
            type_exports: HashMap::new(),
            in_progress: HashSet::new(),
            symbols: IndexVec::new(),
            type_defs: TypeDefs::new(),
            program: Vec::new(),
            cwd: std::env::current_dir()
                .and_then(canonicalize)
                .unwrap_or_default(),
            dump_mask,
            quiet,
        }
    }

    pub fn compile(mut self, entry: &Path, out_dir: &Path) -> Result<PathBuf> {
        self.load(entry, Loc::zero())?;

        let llvm_ctx = Context::create();
        let module = codegen::codegen(
            &llvm_ctx,
            "icy_module",
            &self.symbols,
            &self.type_defs,
            self.program,
        )?;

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

    fn resolve_path(&self, base: &Path, path: &Path, loc: Loc) -> Result<PathBuf> {
        let path = if path.is_absolute() {
            path
        } else {
            &base.join(path)
        };

        match canonicalize(path) {
            Ok(path) => Ok(path),
            Err(e) => err!(
                ErrorKind::ModuleNotFound,
                loc,
                format!("Could not resolve file {:?}: {e}", self.display_path(path))
            ),
        }
    }

    pub fn load(&mut self, path: &Path, loc: Loc) -> Result<ModuleResult> {
        let canonical_entry = self.resolve_path(&self.cwd, path, loc)?;
        self.load_canonical(&canonical_entry, loc)
    }

    fn load_canonical(&mut self, path: &Path, loc: Loc) -> Result<ModuleResult> {
        if let Some(type_exports) = self.type_exports.get(path) {
            return Ok(ModuleResult {
                type_exports: type_exports.clone(),
            });
        }
        if !self.in_progress.insert(path.to_path_buf()) {
            return err!(
                ErrorKind::CircularImport,
                loc,
                format!("Circular import detected: {:?}", self.display_path(path))
            );
        }

        let mut out = String::new();
        let result = self.load_inner(path, loc, &mut out);

        if !out.is_empty() {
            eprint!("{out}");
        }
        self.in_progress.remove(path);
        result
    }

    fn load_inner(&mut self, path: &Path, loc: Loc, out: &mut String) -> Result<ModuleResult> {
        let source = read_to_string(path).map_err(|e| {
            error!(
                ErrorKind::ModuleReadError,
                loc,
                format!("Could not read file {:?}: {e}", self.display_path(path)),
            )
        })?;
        let base = path.parent().unwrap_or_ice(
            loc,
            "a successfully-read file path must have a parent directory",
        );
        let tokens = lexer::lex(&source)?;
        let mut ast = parser::parse(tokens)?;

        if self.dumping(Stage::Parser) {
            Stage::Parser.section(out, self.display_path(path));
            for s in &ast {
                write!(out, "{}", parser::Pretty(&s.node)).unwrap();
            }
        }

        let mut type_deps = HashMap::new();
        for stmt in &mut ast {
            if let SourceStmt::Use {
                path,
                name: _,
                public: _,
            } = &mut stmt.node
            {
                let canon = self.resolve_path(base, &path.node, path.loc)?;
                let dep = self.load_canonical(&canon, path.loc)?;
                type_deps.insert(canon.clone(), dep.type_exports);
                path.node = canon;
            }
        }

        let resolved = resolver::resolve(ast, &mut self.symbols)?;
        let intrinsics = resolved.intrinsics();
        if self.dumping(Stage::Resolver) {
            Stage::Resolver.section(out, self.display_path(path));
            for s in &resolved.ast {
                write!(out, "{}", resolver::Pretty(&s.node, &self.symbols)).unwrap();
            }
        }

        let check_result = checker::check(resolved, &self.symbols, type_deps);
        if !self.quiet {
            for w in &check_result.warnings {
                writeln!(out, "{w}").unwrap();
            }
        }
        let type_exports = Rc::new(check_result.exports);
        self.type_defs.extend(check_result.type_defs);
        let typed_ast = check_result.stmts?;
        if self.dumping(Stage::Checker) {
            Stage::Checker.section(out, self.display_path(path));
            for s in &typed_ast {
                write!(out, "{}", checker::Pretty(&s.node, &self.symbols)).unwrap();
            }
        }

        let cir_stmts = cir::lower(typed_ast, &self.symbols);
        if self.dumping(Stage::Core) {
            Stage::Core.section(out, self.display_path(path));
            for s in &cir_stmts {
                write!(out, "{}", cir::Pretty(&s.node, &self.symbols)).unwrap();
            }
        }

        let mono_stmts = monomorphizer::monomorphize(cir_stmts, &intrinsics);
        if self.dumping(Stage::Mono) {
            Stage::Mono.section(out, self.display_path(path));
            for s in &mono_stmts {
                write!(out, "{}", monomorphizer::Pretty(&s.node, &self.symbols)).unwrap();
            }
        }

        self.program.extend(mono_stmts);
        self.type_exports
            .insert(path.to_path_buf(), type_exports.clone());
        Ok(ModuleResult { type_exports })
    }

    fn dumping(&self, stage: Stage) -> bool {
        self.dump_mask & u8::from(stage) != 0
    }

    fn display_path<'a>(&self, path: &'a Path) -> &'a Path {
        path.strip_prefix(&self.cwd).unwrap_or(path)
    }
}
