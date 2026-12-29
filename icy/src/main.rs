mod checker;
mod cir;
mod codegen;
mod diagnostics;
mod intrinsics;
mod lexer;
mod model;
mod modules;
mod monomorphizer;
mod parser;
mod resolver;

use crate::{model::Stage, modules::Modules};
use clap::Parser;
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

    /// Print intermediate representations to stderr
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
    let args = Args::parse();
    let dumping = !args.dump.is_empty();
    let mut exit_code = ExitCode::SUCCESS;

    for (i, input) in args.inputs.into_iter().enumerate() {
        if i > 0 && (dumping || args.run) {
            eprintln!();
        }

        let code = match compile_file(&input, args.dump.clone(), args.quiet) {
            Ok(out) if args.run => {
                if dumping && !args.quiet {
                    eprintln!();
                }
                run(&out, args.quiet)
            }
            Ok(_) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        };
        if code != ExitCode::SUCCESS {
            exit_code = code;
        }
    }

    exit_code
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
                        eprintln!("`{}` was killed by {status}", file.display());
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

fn compile_file(path: &Path, dump: Vec<Stage>, quiet: bool) -> Result<PathBuf> {
    Modules::new(dump, quiet).compile(path, Path::new("target/icy-out"))
}
