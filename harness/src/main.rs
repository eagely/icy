use std::{
    fs,
    io::{IsTerminal as _, stdout},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn main() {
    let mut paths: Vec<PathBuf> = fs::read_dir("tests")
        .expect("failed to read the tests directory")
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            (path.extension()? == "icy").then_some(path)
        })
        .collect();
    paths.sort();

    let names: Vec<String> = paths
        .iter()
        .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
        .collect();
    println!(
        "{} {} tests: {}",
        paint("running", "36"),
        names.len(),
        names.join(", ")
    );
    println!();

    let total = paths.len();
    let mut passed = 0;
    for path in paths {
        if run(&path) {
            passed += 1;
        }
    }

    let failed = total - passed;
    let summary = format!("{passed} passed, {failed} failed");
    println!("{}", paint(&summary, if failed == 0 { "32" } else { "31" }));

    if failed > 0 {
        std::process::exit(1);
    }
}

fn paint(text: &str, color: &str) -> String {
    if stdout().is_terminal() {
        format!("\x1b[1;{color}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

fn run(path: &Path) -> bool {
    let name = path.file_stem().unwrap().to_string_lossy();
    let expected = fs::read(path.with_extension("out")).unwrap_or_default();
    let input = fs::File::open(path.with_extension("in")).ok();

    let result = Command::new("target/debug/icy")
        .arg(path)
        .args(["--run", "--quiet"])
        .stdin(input.map_or_else(Stdio::null, Stdio::from))
        .output()
        .expect("failed to run the compiler");

    let ok = result.status.success() && result.stdout == expected;
    println!(
        "{} {name}",
        paint(if ok { "ok" } else { "FAIL" }, if ok { "32" } else { "31" })
    );

    if !ok {
        if !result.status.success() {
            println!("  exit: {}", result.status);
        }
        if result.stdout != expected {
            println!("  expected: {:?}", String::from_utf8_lossy(&expected));
            println!("  actual:   {:?}", String::from_utf8_lossy(&result.stdout));
        }
        if !result.stderr.is_empty() {
            print!("{}", String::from_utf8_lossy(&result.stderr));
        }
    }

    ok
}
