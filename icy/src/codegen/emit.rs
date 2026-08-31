use inkwell::{
    OptimizationLevel,
    targets::{CodeModel, FileType, InitializationConfig, RelocMode, Target, TargetMachine},
};
use std::{path::Path, process::Command};

pub fn compile_to_executable(
    module: &inkwell::module::Module,
    out_path: &Path,
) -> Result<(), String> {
    Target::initialize_native(&InitializationConfig::default()).map_err(|e| e.to_string())?;

    let triple = TargetMachine::get_default_triple();
    let target = Target::from_triple(&triple).map_err(|e| e.to_string())?;
    let cpu = TargetMachine::get_host_cpu_name();
    let features = TargetMachine::get_host_cpu_features();

    let machine = target
        .create_target_machine(
            &triple,
            cpu.to_str().unwrap(),
            features.to_str().unwrap(),
            OptimizationLevel::Default,
            RelocMode::Default,
            CodeModel::Default,
        )
        .ok_or("failed to create target machine")?;

    let obj_path = out_path.with_extension("o");
    machine
        .write_to_file(module, FileType::Object, &obj_path)
        .map_err(|e| e.to_string())?;

    // Link against the runtime static lib + libc. Adjust the -L path to
    // wherever `cargo build -p runtime` drops libruntime.a.
    let status = Command::new("cc")
        .arg(&obj_path)
        .arg("-L")
        .arg("target/debug") // TODO: pass this in properly, don't hardcode
        .arg("-lruntime")
        .arg("-lm")
        .arg("-o")
        .arg(out_path)
        .status()
        .map_err(|e| e.to_string())?;

    if !status.success() {
        return Err(format!("linker failed with status {status}"));
    }
    Ok(())
}
