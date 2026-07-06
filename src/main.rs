#![macro_use]
mod checker;
mod diagnostics;
mod interpreter;
mod lexer;
mod model;
mod parser;

use diagnostics::Result;
use interpreter::Interpreter;
use lexer::Lexer;
use parser::Parser;
use std::{
    env::args,
    fs::{self, read_dir},
    process::ExitCode,
};

fn main() -> ExitCode {
    let args: Vec<String> = args().collect();

    if args.len() > 1 {
        let path = PathBuf::from(&args[1]);
        if path.is_file() {
            return run_file(&path);
        }
        eprintln!("Error: '{}' is not a file.", path.display());
        return ExitCode::FAILURE;
    }

    test()
}

fn run_file(path: &PathBuf) -> ExitCode {
    match fs::read_to_string(path) {
        Ok(content) => match run(&content, path.clone()) {
            Ok(()) => {
                println!(
                    "\x1b[32mSUCCESS\x1b[0m {} completed successfully.",
                    path.display()
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!(
                    "\x1b[31mFAILED\x1b[0m {} failed with error: {e}",
                    path.display()
                );
                ExitCode::FAILURE
            }
        },
        Err(e) => {
            eprintln!("Failed to load file {}: {e}", path.display());
            ExitCode::FAILURE
        }
    }
}

fn test() -> ExitCode {
    let tests = match read_dir("tests") {
        Ok(entries) => entries,
        Err(e) => {
            eprintln!("Error: Failed to read the tests directory: {e}");
            return ExitCode::FAILURE;
        }
    };

    let mut failed_tests = Vec::new();

    for test in tests {
        let path = match test {
            Ok(entry) => entry.path(),
            Err(e) => {
                eprintln!("Error while instantiating test: {e}");
                return ExitCode::FAILURE;
            }
        };
        if path.is_file() {
            match fs::read_to_string(&path) {
                Ok(content) => match run(&content, path.clone()) {
                    Ok(()) => println!(
                        "\x1b[32mSUCCESS\x1b[0m {} completed successfully.",
                        path.display()
                    ),
                    Err(e) => {
                        eprintln!(
                            "\x1b[31mFAILED\x1b[0m {} failed with error: {e}",
                            path.display()
                        );
                        failed_tests.push(path.display().to_string());
                    }
                },
                Err(e) => {
                    eprintln!("Failed to load test {}: {e}", path.display());
                    return ExitCode::FAILURE;
                }
            }
        }
    }

    if !failed_tests.is_empty() {
        eprintln!("The following tests failed:");
        for test in failed_tests {
            eprintln!("- {test}");
        }
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

use std::path::PathBuf;

use crate::{
    checker::{Checker, InferCtx, TyEnv},
    interpreter::env::EnvBuilder,
};

fn run(source: &str, file_path: PathBuf) -> Result<()> {
    let mut lexer = Lexer::new();
    let tokens = lexer.lex(source)?;

    let mut parser = Parser::new();
    let ast = parser.parse(tokens)?;

    let mut ctx = InferCtx::new();
    let mut checker = Checker::with_file(TyEnv::root(&mut ctx), ctx, file_path.clone());
    let outcome = checker.check(ast);
    for w in &outcome.warnings {
        println!("{w}");
    }

    let ast = outcome.stmts?;

    let environment = EnvBuilder::default().build();
    environment.borrow_mut().add_builtins();
    let mut interpreter = Interpreter::with_file(environment, file_path);
    interpreter.interpret(ast)?;

    Ok(())
}
