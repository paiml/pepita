//! Gate-hardening regression tests.
//!
//! Verifies that local/CI quality gates in `Makefile` and integration test
//! suites fail closed instead of silently passing when tools are missing,
//! underlying checks fail, or test files become vacuous.

#[cfg(unix)]
mod unix_makefile_gates {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    fn repo_root() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR"))
    }

    struct TempBinDir(PathBuf);

    impl TempBinDir {
        fn new(label: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("pepita-gate-test-{label}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("create temp bin dir");
            Self(dir)
        }

        fn write_script(&self, name: &str, body: &str) {
            let path = self.0.join(name);
            fs::write(&path, body).expect("write stub script");
            let mut perms = fs::metadata(&path).expect("metadata").permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&path, perms).expect("chmod +x");
        }
    }

    impl Drop for TempBinDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn makefile_coverage_check_fails_when_llvm_cov_exits_nonzero() {
        let stubs = TempBinDir::new("cov-fail");
        stubs.write_script("cargo-llvm-cov", "#!/bin/sh\nexit 1\n");
        stubs.write_script("cargo", "#!/bin/sh\nexit 1\n");

        let path_env = format!("{}:/usr/bin:/bin", stubs.0.display());
        let out = Command::new("make")
            .arg("-f")
            .arg(repo_root().join("Makefile"))
            .arg("coverage-check")
            .current_dir(repo_root())
            .env("PATH", path_env)
            .output()
            .expect("run make coverage-check");

        assert!(
            !out.status.success(),
            "make coverage-check must exit non-zero when cargo llvm-cov fails; stdout={}, stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
    }

    #[test]
    fn makefile_coverage_check_fails_when_tool_missing() {
        let out = Command::new("make")
            .arg("-f")
            .arg(repo_root().join("Makefile"))
            .arg("coverage-check")
            .current_dir(repo_root())
            .env("PATH", "/usr/bin:/bin")
            .output()
            .expect("run make coverage-check without cargo-llvm-cov");

        assert!(
            !out.status.success(),
            "make coverage-check must fail closed when cargo-llvm-cov is missing; stdout={}, stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
    }

    #[test]
    fn makefile_mutation_fails_when_tool_missing() {
        let out = Command::new("make")
            .arg("-f")
            .arg(repo_root().join("Makefile"))
            .arg("mutation")
            .current_dir(repo_root())
            .env("PATH", "/usr/bin:/bin")
            .output()
            .expect("run make mutation without cargo-mutants");

        assert!(
            !out.status.success(),
            "make mutation must fail closed when cargo-mutants is missing; stdout={}, stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
    }

    #[test]
    fn makefile_audit_fails_when_tools_missing() {
        let out = Command::new("make")
            .arg("-f")
            .arg(repo_root().join("Makefile"))
            .arg("audit")
            .current_dir(repo_root())
            .env("PATH", "/usr/bin:/bin")
            .output()
            .expect("run make audit without cargo-audit/cargo-deny");

        assert!(
            !out.status.success(),
            "make audit must fail closed when cargo-audit or cargo-deny is missing; stdout={}, stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
    }
}

#[test]
fn makefile_audit_and_lint_cover_full_gate_surface() {
    let makefile =
        std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("Makefile"))
            .expect("read Makefile");

    assert!(
        makefile.contains("cargo deny check advisories licenses sources"),
        "Makefile audit target must check advisories, licenses, and sources (matching CI)"
    );
    assert!(
        makefile.contains("cargo clippy --all-targets --all-features -- -D warnings"),
        "Makefile lint/clippy must check --all-targets --all-features with -D warnings"
    );
}

#[test]
fn integration_tests_are_not_vacuous() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    for rel in ["tests/property_test.rs", "tests/regression_test.rs"] {
        let src = std::fs::read_to_string(root.join(rel)).expect("read test file");
        assert!(
            src.contains("pepita::"),
            "{rel} must exercise crate symbols from `pepita::`, not vacuous stdlib tautologies"
        );
    }
}
