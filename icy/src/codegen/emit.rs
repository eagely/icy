use crate::{
    diagnostics::{ErrorKind, Result, UnwrapOrIce},
    error,
    model::Loc,
};
use inkwell::{
    OptimizationLevel,
    module::Linkage,
    passes::PassBuilderOptions,
    targets::{CodeModel, FileType, InitializationConfig, RelocMode, Target, TargetMachine},
};
use std::{
    path::{Path, PathBuf},
    process::Command,
};

pub fn compile_to_executable(module: &inkwell::module::Module, out_path: &Path) -> Result<()> {
    Target::initialize_native(&InitializationConfig::default()).map_err(|e| {
        error!(
            ErrorKind::ToolchainError,
            Loc::zero(),
            format!("failed to initialize native target: {e}")
        )
    })?;

    let triple = TargetMachine::get_default_triple();

    let target = Target::from_triple(&triple).map_err(|e| {
        error!(
            ErrorKind::ToolchainError,
            Loc::zero(),
            format!("unsupported target triple `{triple}`: {e}")
        )
    })?;

    let cpu = TargetMachine::get_host_cpu_name();
    let cpu_str = cpu
        .to_str()
        .unwrap_or_ice(Loc::zero(), "host CPU name isn't valid UTF-8");

    let features = TargetMachine::get_host_cpu_features();
    let features_str = features
        .to_str()
        .unwrap_or_ice(Loc::zero(), "host CPU features string isn't valid UTF-8");

    let machine = target
        .create_target_machine(
            &triple,
            cpu_str,
            features_str,
            OptimizationLevel::Default,
            RelocMode::PIC,
            CodeModel::Default,
        )
        .ok_or_else(|| {
            error!(
                ErrorKind::ToolchainError,
                Loc::zero(),
                format!("failed to create a target machine for `{triple}`")
            )
        })?;

    for f in module.get_functions() {
        if f.count_basic_blocks() > 0 && f.get_name().to_str() != Ok("main") {
            f.set_linkage(Linkage::Internal);
        }
    }

    module.set_triple(&triple);
    module.set_data_layout(&machine.get_target_data().get_data_layout());

    module
        .run_passes("default<O2>", &machine, PassBuilderOptions::create())
        .map_err(|e| {
            error!(
                ErrorKind::ToolchainError,
                Loc::zero(),
                format!("optimization passes failed: {}", e.to_string())
            )
        })?;

    let mut obj_os = out_path.as_os_str().to_owned();
    obj_os.push(".o");
    let obj_path = PathBuf::from(obj_os);
    machine
        .write_to_file(module, FileType::Object, &obj_path)
        .map_err(|e| {
            error!(
                ErrorKind::IoError,
                Loc::zero(),
                format!("failed to write object file `{}`: {e}", obj_path.display())
            )
        })?;

    let exe = std::env::current_exe().map_err(|e| {
        error!(
            ErrorKind::IoError,
            Loc::zero(),
            format!("failed to locate the compiler executable: {e}")
        )
    })?;
    let mut lib_dir = exe.parent().map_or_default(Path::to_path_buf);
    if lib_dir.file_name().is_some_and(|n| n == "deps") {
        lib_dir.pop();
    }

    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".to_string());
    let mut parts = cc.split_whitespace();
    let cc = parts.next().unwrap_or("cc");

    let status = Command::new(cc)
        .args(parts)
        .arg(&obj_path)
        .arg("-L")
        .arg(&lib_dir)
        .arg("-lruntime")
        .arg("-lgc")
        .arg("-lm")
        .arg("-o")
        .arg(out_path)
        .status();

    let _ = std::fs::remove_file(&obj_path);

    let status = status.map_err(|e| {
        error!(
            ErrorKind::IoError,
            Loc::zero(),
            format!("failed to invoke `{cc}`: {e}")
        )
    })?;

    if !status.success() {
        return Err(error!(
            ErrorKind::LinkError,
            Loc::zero(),
            format!("linking failed with status {status}")
        ));
    }

    Ok(())
}
