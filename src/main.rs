mod checker;
mod diagnostics;
mod interpreter;
mod lexer;
mod model;
mod modules;
mod parser;

use crate::{model::Loc, modules::Modules};
use diagnostics::Result;
use std::{
    env::args,
    fs::read_dir,
    path::{Path, PathBuf},
    process::ExitCode,
    rc::Rc,
};

fn main() -> ExitCode {
    let args: Vec<String> = args().collect();

    if args.len() > 1 {
        let path: Rc<Path> = Rc::from(PathBuf::from(&args[1]).as_path());
        if path.is_file() {
            return run_file(path);
        }
        eprintln!("Error: {path:?} is not a file.");
        return ExitCode::FAILURE;
    }

    test()
}

fn run_file(path: Rc<Path>) -> ExitCode {
    match run(path.clone()) {
        Ok(()) => {
            println!("\x1b[32mSUCCESS\x1b[0m {path:?} completed successfully.",);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("\x1b[31mFAILED\x1b[0m {path:?} failed with error: {e}",);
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
        let path: Rc<Path> = match test {
            Ok(entry) => Rc::from(entry.path().as_path()),
            Err(e) => {
                eprintln!("Error while instantiating test: {e}");
                return ExitCode::FAILURE;
            }
        };

        match run(path.clone()) {
            Ok(()) => println!("\x1b[32mSUCCESS\x1b[0m {path:?} completed successfully.",),
            Err(e) => {
                eprintln!("\x1b[31mFAILED\x1b[0m {path:?} failed with error: {e}",);
                failed_tests.push(path);
            }
        }
    }

    if !failed_tests.is_empty() {
        eprintln!("The following tests failed:");
        for test in failed_tests {
            eprintln!("- {test:?}");
        }
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn run(path: Rc<Path>) -> Result<()> {
    let mut modules = Modules::new();
    modules.load(path, Rc::new(Loc { row: 0, col: 0 }))?;

    Ok(())
}
