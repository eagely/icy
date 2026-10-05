mod checker;
mod cir;
mod codegen;
mod diagnostics;
mod lexer;
mod model;
mod modules;
mod monomorphizer;
mod parser;
mod resolver;

use crate::{model::Stage, modules::Modules};
use clap::{CommandFactory, Parser};
use diagnostics::Result;
use std::{
    io::IsTerminal as _,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

#[derive(Parser, Debug)]
#[command(version, about, long_about = None, after_help = "\
Examples:
  icy main.icy                        compile only
  icy main.icy --run                  compile and run
  icy a.icy b.icy --run               compile and run each file separately
  icy main.icy --dump checker,mono    print intermediate representations
  icy main.icy --dump all --run       print every intermediate representation, then run"
)]
struct Args {
    /// Source files to compile
    #[arg(required = true, value_name = "FILE")]
    inputs: Vec<PathBuf>,

    /// Print intermediate representatons to stderr
    #[arg(long, short, value_enum, value_delimiter = ',')]
    dump: Vec<Stage>,

    /// Run each executable after compiling it
    #[arg(long, short)]
    run: bool,

    /// Suppress status messages and warnings
    #[arg(long, short)]
    quiet: bool,
}

fn main() -> ExitCode {
    Args::command().debug_assert();
    let args = Args::parse();
    let dump = args.dump.iter().fold(0u8, |mask, s| mask | u8::from(*s));
    let dumping = !args.dump.is_empty();
    let mut failed = false;

    for (i, input) in args.inputs.into_iter().enumerate() {
        if i > 0 && (dumping || args.run) {
            eprintln!();
        }

        let out = match compile_file(&input, dump, args.quiet) {
            Ok(out) => out,
            Err(e) => {
                eprintln!("{e}");
                failed = true;
                continue;
            }
        };

        if args.run {
            if dumping && !args.quiet {
                eprintln!();
            }
            if run(&out, args.quiet) != ExitCode::SUCCESS {
                failed = true;
            }
        }
    }

    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn run(file: &Path, quiet: bool) -> ExitCode {
    if !quiet {
        if std::io::stderr().is_terminal() {
            eprintln!("\x1b[1;36mRunning\x1b[0m `{}`", file.display());
        } else {
            eprintln!("Running `{}`", file.display());
        }
    }

    match Command::new(file).status() {
        Ok(status) => {
            if let Some(code) = status.code() {
                ExitCode::from(code as u8)
            } else {
                #[cfg(unix)]
                {
                    use std::os::unix::process::ExitStatusExt;
                    if let Some(sig) = status.signal() {
                        return ExitCode::from((128 + sig) as u8);
                    }
                }
                ExitCode::FAILURE
            }
        }
        Err(e) => {
            eprintln!("could not run {}: {e}", file.display());
            ExitCode::FAILURE
        }
    }
}

fn compile_file(path: &Path, dump: u8, quiet: bool) -> Result<PathBuf> {
    Modules::new(dump, quiet).compile(path, Path::new("target/icy-out"))
}
