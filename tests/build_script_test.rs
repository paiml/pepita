//! Regression tests for zero-dependency `build.rs`, build fingerprint stability,
//! and lean dev/test build configuration.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct TempWorkspace(PathBuf);

impl TempWorkspace {
    fn new(label: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("pepita-build-test-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp workspace");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn manifest_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn build_rs_has_zero_external_build_dependencies() {
    let cargo_toml =
        fs::read_to_string(manifest_dir().join("Cargo.toml")).expect("read Cargo.toml");
    assert!(
        !cargo_toml.contains("serde_yaml_ng"),
        "Cargo.toml must not depend on serde_yaml_ng (pulls unmaintained unsafe-libyaml, RUSTSEC-2024-0449)"
    );
    assert!(
        !cargo_toml.contains("[build-dependencies]"),
        "Cargo.toml should have zero [build-dependencies] so clean builds stay fast and dependency-free"
    );
}

#[test]
fn criterion_and_test_profiles_avoid_unused_compile_bloat() {
    let cargo_toml =
        fs::read_to_string(manifest_dir().join("Cargo.toml")).expect("read Cargo.toml");
    assert!(
        !cargo_toml.contains("html_reports"),
        "criterion dev-dependency must not pull unused html_reports/plotters crates into cargo test"
    );
    assert!(
        cargo_toml.contains("[profile.test.package.\"*\"]"),
        "Cargo.toml must strip DWARF debuginfo for external test dependencies via [profile.test.package.\"*\"]"
    );
}

#[test]
fn build_rs_compiles_standalone_and_enforces_binding_yaml_contract() {
    let ws = TempWorkspace::new("standalone");
    let bin_path = ws.path().join(format!("build_script{}", std::env::consts::EXE_SUFFIX));
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());

    let compile = Command::new(&rustc)
        .arg("--edition=2021")
        .arg(manifest_dir().join("build.rs"))
        .arg("-o")
        .arg(&bin_path)
        .output()
        .expect("invoke rustc on build.rs");
    assert!(
        compile.status.success(),
        "build.rs must compile with zero external crates; stderr:\n{}",
        String::from_utf8_lossy(&compile.stderr)
    );

    // Case 1: missing sibling provable-contracts -> emits none and MUST NOT emit
    // cargo:rerun-if-changed for a nonexistent file (which forces unconditional rebuilds).
    let crate_missing = ws.path().join("case1").join("pepita");
    fs::create_dir_all(&crate_missing).expect("create case1 crate dir");
    let out_missing = Command::new(&bin_path)
        .env("CARGO_MANIFEST_DIR", &crate_missing)
        .output()
        .expect("run build.rs without binding.yaml");
    assert!(out_missing.status.success(), "missing binding.yaml must succeed");
    let stdout_missing = String::from_utf8_lossy(&out_missing.stdout);
    assert!(
        stdout_missing.contains("cargo:rustc-env=CONTRACT_BINDING_SOURCE=none"),
        "expected CONTRACT_BINDING_SOURCE=none; got:\n{stdout_missing}"
    );
    assert!(
        stdout_missing.contains("cargo:rerun-if-changed=build.rs"),
        "expected cargo:rerun-if-changed=build.rs; got:\n{stdout_missing}"
    );
    assert!(
        !stdout_missing.contains("binding.yaml"),
        "must not emit cargo:rerun-if-changed for nonexistent binding.yaml; got:\n{stdout_missing}"
    );

    // Case 2: valid provable-contracts/contracts/pepita/binding.yaml -> emits exact env vars.
    let crate_valid = ws.path().join("case2").join("pepita");
    let contracts_dir = ws.path().join("case2").join("provable-contracts/contracts/pepita");
    fs::create_dir_all(&crate_valid).expect("create case2 crate dir");
    fs::create_dir_all(&contracts_dir).expect("create case2 contracts dir");
    let valid_yaml = "\
version: 1.0.0
target_crate: pepita
critical_path:
- send
- connect
bindings:
- contract: error-handling-v1.yaml
  equation: send
  function: send
  module_path: pepita::src::virtio::send
  status: implemented
- contract: \"configuration-v1.yaml\"
  equation: 'connect'
  function: connect
  status: implemented # trailing comment
- contract: io-uring-roundtrip-v1.yaml
  equation: sqe_cqe_correlation
  status: partial
";
    fs::write(contracts_dir.join("binding.yaml"), valid_yaml).expect("write valid binding.yaml");

    let out_valid = Command::new(&bin_path)
        .env("CARGO_MANIFEST_DIR", &crate_valid)
        .output()
        .expect("run build.rs with valid binding.yaml");
    assert!(
        out_valid.status.success(),
        "valid binding.yaml must succeed; stderr:\n{}",
        String::from_utf8_lossy(&out_valid.stderr)
    );
    let stdout_valid = String::from_utf8_lossy(&out_valid.stdout);
    for expected in [
        "cargo:rustc-env=CONTRACT_ERROR_HANDLING_V1_SEND=implemented",
        "cargo:rustc-env=CONTRACT_CONFIGURATION_V1_CONNECT=implemented",
        "cargo:rustc-env=CONTRACT_IO_URING_ROUNDTRIP_V1_SQE_CQE_CORRELATION=partial",
        "cargo:rustc-env=CONTRACT_BINDING_SOURCE=binding.yaml",
        "cargo:rustc-env=CONTRACT_TOTAL=3",
        "cargo:rustc-env=CONTRACT_IMPLEMENTED=2",
        "cargo:rerun-if-changed=",
    ] {
        assert!(stdout_valid.contains(expected), "missing `{expected}` in stdout:\n{stdout_valid}");
    }

    // Case 3: malformed existing binding.yaml -> must fail closed (non-zero exit).
    let crate_bad = ws.path().join("case3").join("pepita");
    let bad_contracts = ws.path().join("case3").join("provable-contracts/contracts/pepita");
    fs::create_dir_all(&crate_bad).expect("create case3 crate dir");
    fs::create_dir_all(&bad_contracts).expect("create case3 contracts dir");
    let bad_yaml = "\
version: 1.0.0
target_crate: pepita
bindings:
- contract: broken-v1.yaml
  equation: missing_status_field
";
    fs::write(bad_contracts.join("binding.yaml"), bad_yaml).expect("write bad binding.yaml");

    let out_bad = Command::new(&bin_path)
        .env("CARGO_MANIFEST_DIR", &crate_bad)
        .output()
        .expect("run build.rs with malformed binding.yaml");
    assert!(
        !out_bad.status.success(),
        "malformed existing binding.yaml must fail closed; stdout:\n{}",
        String::from_utf8_lossy(&out_bad.stdout)
    );
}
