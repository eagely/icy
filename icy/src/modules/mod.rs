use crate::{
    checker::{self, Scheme},
    cir::{self, CirStmt},
    codegen::{self, compile_to_executable},
    diagnostics::{ErrorKind, Result, UnwrapOrIce as _},
    err, error, lexer,
    model::{Loc, Located, Stage, TypeDefs},
    monomorphizer,
    parser::{self, SourceStmt},
    resolver::{self, ModuleInterface, SymbolId, SymbolTable},
};
use inkwell::context::Context;
use std::{
    collections::{HashMap, HashSet},
    fmt::Write as _,
    fs::{canonicalize, read_to_string},
    path::{Path, PathBuf},
    rc::Rc,
};

pub struct Modules {
    interfaces: HashMap<PathBuf, Rc<ModuleInterface>>,
    in_progress: HashSet<PathBuf>,
    table: SymbolTable,
    schemes: HashMap<SymbolId, Scheme>,
    type_defs: TypeDefs,
    cir: Vec<Located<CirStmt>>,
    cwd: PathBuf,
    dump_mask: u8,
    quiet: bool,
}

impl Modules {
    pub fn new(dump_mask: u8, quiet: bool) -> Self {
        Self {
            interfaces: HashMap::new(),
            in_progress: HashSet::new(),
            table: SymbolTable::new(),
            schemes: HashMap::new(),
            type_defs: TypeDefs::new(),
            cir: Vec::new(),
            cwd: std::env::current_dir()
                .and_then(canonicalize)
                .unwrap_or_default(),
            dump_mask,
            quiet,
        }
    }

    pub fn compile(mut self, entry: &Path, out_dir: &Path) -> Result<PathBuf> {
        self.load(entry, Loc::zero())?;

        let display = self.display_path(entry).to_path_buf();
        let dump_mono = self.dumping(Stage::Mono);
        let Self {
            table,
            type_defs,
            cir,
            ..
        } = self;

        let mono_stmts = monomorphizer::monomorphize(cir, &table.intrinsics);
        if dump_mono {
            let mut out = String::new();
            Stage::Mono.section(&mut out, &display);
            for s in &mono_stmts {
                write!(out, "{}", monomorphizer::Pretty(&s.node, &table.names)).unwrap();
            }
            eprint!("{out}");
        }

        let llvm_ctx = Context::create();
        let module = codegen::codegen(
            &llvm_ctx,
            "icy_module",
            &table.names,
            &type_defs,
            mono_stmts,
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

    fn load(&mut self, path: &Path, loc: Loc) -> Result<Rc<ModuleInterface>> {
        let canonical_entry = self.resolve_path(&self.cwd, path, loc)?;
        self.load_canonical(&canonical_entry, loc)
    }

    fn load_canonical(&mut self, path: &Path, loc: Loc) -> Result<Rc<ModuleInterface>> {
        if let Some(interface) = self.interfaces.get(path) {
            return Ok(interface.clone());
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

    fn load_inner(
        &mut self,
        path: &Path,
        loc: Loc,
        out: &mut String,
    ) -> Result<Rc<ModuleInterface>> {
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

        let mut imports = HashMap::new();
        for stmt in &mut ast {
            if let SourceStmt::Use {
                path: import_path, ..
            } = &mut stmt.node
            {
                let canon = self.resolve_path(base, &import_path.node, import_path.loc)?;
                let interface = self.load_canonical(&canon, import_path.loc)?;
                imports.insert(canon.clone(), interface);
                import_path.node = canon;
            }
        }

        let resolved = resolver::resolve(ast, &mut self.table, &imports)?;
        if self.dumping(Stage::Resolver) {
            Stage::Resolver.section(out, self.display_path(path));
            for s in &resolved.ast {
                write!(out, "{}", resolver::Pretty(&s.node, &self.table.names)).unwrap();
            }
        }

        let interface = Rc::new(resolved.interface);
        let check_result = checker::check(
            resolved.ast,
            &interface.items,
            &self.table.names,
            &self.table.intrinsics,
            &self.schemes,
            &mut self.type_defs,
        );
        if !self.quiet {
            for w in &check_result.warnings {
                writeln!(out, "{w}").unwrap();
            }
        }
        let typed_ast = check_result.stmts?;
        self.schemes.extend(check_result.schemes);
        if self.dumping(Stage::Checker) {
            Stage::Checker.section(out, self.display_path(path));
            for s in &typed_ast {
                write!(out, "{}", checker::Pretty(&s.node, &self.table.names)).unwrap();
            }
        }

        let cir_stmts = cir::lower(typed_ast, &self.table.names);
        if self.dumping(Stage::Core) {
            Stage::Core.section(out, self.display_path(path));
            for s in &cir_stmts {
                write!(out, "{}", cir::Pretty(&s.node, &self.table.names)).unwrap();
            }
        }

        self.cir.extend(cir_stmts);
        self.interfaces
            .insert(path.to_path_buf(), interface.clone());
        Ok(interface)
    }

    fn dumping(&self, stage: Stage) -> bool {
        self.dump_mask & u8::from(stage) != 0
    }

    fn display_path<'a>(&self, path: &'a Path) -> &'a Path {
        path.strip_prefix(&self.cwd).unwrap_or(path)
    }
}
