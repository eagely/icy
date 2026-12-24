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
    fmt::{Display, Write as _},
    fs::{canonicalize, read_to_string},
    mem::take,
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
    dumped: Vec<Stage>,
    quiet: bool,
}

impl Modules {
    pub fn new(dumped: Vec<Stage>, quiet: bool) -> Self {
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
            dumped,
            quiet,
        }
    }

    pub fn compile(mut self, entry: &Path, out_dir: &Path) -> Result<PathBuf> {
        self.load(entry, None)?;

        let mono_stmts = monomorphizer::monomorphize(take(&mut self.cir), &self.table.intrinsics);
        let mut out = String::new();
        let pretty = mono_stmts
            .iter()
            .map(|s| monomorphizer::Pretty(&s.node, &self.table.names));
        self.dump(Stage::Mono, entry, pretty, &mut out);
        eprint!("{out}");

        let llvm_ctx = Context::create();
        let module = codegen::codegen(
            &llvm_ctx,
            "icy_module",
            &self.table.names,
            &self.type_defs,
            mono_stmts,
        )?;

        module.verify().unwrap_or_ice(
            Loc::zero(),
            "LLVM module failed verification, codegen emitted invalid IR",
        );
        std::fs::create_dir_all(out_dir).map_err(|e| {
            error!(
                ErrorKind::IoError,
                None,
                format!("Could not create output directory: {e}")
            )
        })?;
        let out_path = out_dir.join(entry.file_stem().unwrap_or_default());
        compile_to_executable(&module, &out_path)?;
        Ok(out_path)
    }

    fn resolve_path(&self, base: &Path, path: &Path, loc: Option<Loc>) -> Result<PathBuf> {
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

    fn load(&mut self, path: &Path, loc: Option<Loc>) -> Result<Rc<ModuleInterface>> {
        let canonical_entry = self.resolve_path(&self.cwd, path, loc)?;
        self.load_canonical(&canonical_entry, loc)
    }

    fn load_canonical(&mut self, path: &Path, loc: Option<Loc>) -> Result<Rc<ModuleInterface>> {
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
        loc: Option<Loc>,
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
            Loc::zero(),
            "a successfully-read file path must have a parent directory",
        );
        let file = self.display_path(path).display().to_string().leak();
        let tokens = lexer::lex(&source, file)?;
        let mut ast = parser::parse(tokens)?;

        let pretty = ast.iter().map(|s| parser::Pretty(&s.node));
        self.dump(Stage::Parser, path, pretty, out);

        let mut imports = HashMap::new();
        for stmt in &mut ast {
            if let SourceStmt::Use {
                path: import_path, ..
            } = &mut stmt.node
            {
                let canon = self.resolve_path(base, &import_path.node, Some(import_path.loc))?;
                let interface = self.load_canonical(&canon, Some(import_path.loc))?;
                imports.insert(canon.clone(), interface);
                import_path.node = canon;
            }
        }

        let resolved = resolver::resolve(ast, &mut self.table, &imports)?;
        let pretty = resolved
            .ast
            .iter()
            .map(|s| resolver::Pretty(&s.node, &self.table.names));
        self.dump(Stage::Resolver, path, pretty, out);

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
        let pretty = typed_ast
            .iter()
            .map(|s| checker::Pretty(&s.node, &self.table.names));
        self.dump(Stage::Checker, path, pretty, out);

        let cir_stmts = cir::lower(typed_ast, &self.table.names);
        let pretty = cir_stmts
            .iter()
            .map(|s| cir::Pretty(&s.node, &self.table.names));
        self.dump(Stage::Core, path, pretty, out);

        self.cir.extend(cir_stmts);
        self.interfaces
            .insert(path.to_path_buf(), interface.clone());
        Ok(interface)
    }

    fn dump(
        &self,
        stage: Stage,
        path: &Path,
        stmts: impl Iterator<Item = impl Display>,
        out: &mut String,
    ) {
        if self.dumped.contains(&stage) || self.dumped.contains(&Stage::All) {
            stage.section(out, self.display_path(path));
            for stmt in stmts {
                write!(out, "{stmt}").unwrap();
            }
        }
    }

    fn display_path<'a>(&self, path: &'a Path) -> &'a Path {
        path.strip_prefix(&self.cwd).unwrap_or(path)
    }
}
