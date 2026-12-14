#![forbid(unsafe_code)]

mod deps;
mod dialog_sizes;
mod feature_map;
mod file_size;
mod manifests;
mod no_unwrap;
mod resources;
mod unsafe_boundary;
mod walk;

use std::env;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn run_check(
    name: &str,
    f: impl FnOnce(&Path) -> Result<(), String>,
    root: &Path,
) -> Result<(), String> {
    f(root).map_err(|e| format!("[{name} FAILED]\n{e}"))?;
    println!("[ok] {name}");
    Ok(())
}

fn main() -> ExitCode {
    let cmd = env::args().nth(1).unwrap_or_else(|| "check-all".into());
    let root = repo_root();
    let result = match cmd.as_str() {
        "check-deps" => run_check("check-deps", deps::check, &root),
        "check-resources" => run_check("check-resources", resources::check, &root),
        "check-no-unwrap" => run_check("check-no-unwrap", no_unwrap::check, &root),
        "check-feature-map" => run_check("check-feature-map", feature_map::check, &root),
        "check-manifests" => run_check("check-manifests", manifests::check, &root),
        "check-file-size" => run_check("check-file-size", file_size::check, &root),
        "check-unsafe-boundary" => {
            run_check("check-unsafe-boundary", unsafe_boundary::check, &root)
        }
        "check-dialog-sizes" => run_check("check-dialog-sizes", dialog_sizes::check, &root),
        "check-all" => {
            let checks: &[(&str, fn(&Path) -> Result<(), String>)] = &[
                ("check-deps", deps::check),
                ("check-resources", resources::check),
                ("check-no-unwrap", no_unwrap::check),
                ("check-feature-map", feature_map::check),
                ("check-manifests", manifests::check),
                ("check-file-size", file_size::check),
                ("check-unsafe-boundary", unsafe_boundary::check),
                ("check-dialog-sizes", dialog_sizes::check),
            ];
            let mut failures = Vec::new();
            for (name, f) in checks {
                if let Err(e) = run_check(name, f, &root) {
                    failures.push(e);
                }
            }
            if failures.is_empty() {
                Ok(())
            } else {
                Err(failures.join("\n\n"))
            }
        }
        other => Err(format!(
            "unknown xtask command `{other}`. Use: check-all | check-deps | check-resources | check-no-unwrap | check-feature-map | check-manifests | check-file-size | check-unsafe-boundary | check-dialog-sizes"
        )),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("{msg}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_deterministic_gates_pass_on_workspace() {
        let root = repo_root();
        deps::check(&root).expect("check-deps");
        resources::check(&root).expect("check-resources");
        no_unwrap::check(&root).expect("check-no-unwrap");
        feature_map::check(&root).expect("check-feature-map");
        manifests::check(&root).expect("check-manifests");
        file_size::check(&root).expect("check-file-size");
        unsafe_boundary::check(&root).expect("check-unsafe-boundary");
        dialog_sizes::check(&root).expect("check-dialog-sizes");
    }
}
