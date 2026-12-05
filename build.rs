// build.rs — zero-dependency provable-contracts binding enforcement (L1)
#![allow(clippy::cast_possible_truncation)]

use std::path::{Path, PathBuf};
use std::process;

struct Binding {
    contract: String,
    equation: String,
    status: String,
}

#[derive(Default)]
struct PartialBinding {
    contract: Option<String>,
    equation: Option<String>,
    status: Option<String>,
}

impl PartialBinding {
    fn assign(&mut self, key: &str, value: String) {
        match key {
            "contract" => self.contract = Some(value),
            "equation" => self.equation = Some(value),
            "status" => self.status = Some(value),
            _ => {}
        }
    }

    fn finish(self, index: usize) -> Result<Binding, String> {
        let contract = require_field(self.contract, index, "contract")?;
        let equation = require_field(self.equation, index, "equation")?;
        let status = require_field(self.status, index, "status")?;
        Ok(Binding { contract, equation, status })
    }
}

fn require_field(value: Option<String>, index: usize, name: &str) -> Result<String, String> {
    value.filter(|v| !v.is_empty()).ok_or_else(|| format!("binding #{index} missing `{name}`"))
}

fn strip_quotes(s: &str) -> Option<&str> {
    s.strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .or_else(|| s.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
}

fn unquote_yaml_scalar(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(inner) = strip_quotes(trimmed) {
        return inner.to_string();
    }
    let without_comment = trimmed.split(" #").next().unwrap_or(trimmed).trim();
    strip_quotes(without_comment).unwrap_or(without_comment).to_string()
}

fn parse_key_value(fragment: &str) -> Option<(&str, String)> {
    let (key, rest) = fragment.split_once(':')?;
    let key = key.trim();
    if key.is_empty() {
        return None;
    }
    Some((key, unquote_yaml_scalar(rest)))
}

#[derive(Default)]
struct BindingParser {
    current: Option<PartialBinding>,
    out: Vec<Binding>,
}

impl BindingParser {
    fn feed_line(&mut self, trimmed: &str) -> Result<(), String> {
        if let Some(after_dash) = trimmed.strip_prefix('-') {
            self.flush_current()?;
            let mut next = PartialBinding::default();
            if let Some((k, v)) = parse_key_value(after_dash.trim()) {
                next.assign(k, v);
            }
            self.current = Some(next);
            return Ok(());
        }
        if let (Some(entry), Some((k, v))) = (self.current.as_mut(), parse_key_value(trimmed)) {
            entry.assign(k, v);
        }
        Ok(())
    }

    fn flush_current(&mut self) -> Result<(), String> {
        if let Some(prev) = self.current.take() {
            self.out.push(prev.finish(self.out.len() + 1)?);
        }
        Ok(())
    }

    fn finish(mut self) -> Result<Vec<Binding>, String> {
        self.flush_current()?;
        Ok(self.out)
    }
}

fn find_bindings_start(lines: &[&str]) -> Option<(usize, bool)> {
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            if let Some(rest) = trimmed.strip_prefix("bindings:") {
                return Some((idx + 1, rest.trim() == "[]"));
            }
        }
    }
    None
}

fn parse_bindings_yaml(yaml: &str) -> Result<Vec<Binding>, String> {
    let lines: Vec<&str> = yaml.lines().collect();
    let Some((start, is_empty)) = find_bindings_start(&lines) else {
        return Err("missing top-level `bindings:` section".to_string());
    };
    if is_empty {
        return Ok(Vec::new());
    }

    let mut parser = BindingParser::default();
    for line in &lines[start..] {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 && !trimmed.starts_with('-') {
            break;
        }
        parser.feed_line(trimmed)?;
    }
    parser.finish()
}

fn emit_existing_watch_path(binding_path: &Path, contracts_root: &Path) {
    // Only watch paths that exist; Cargo treats nonexistent rerun-if-changed
    // paths as permanently dirty, forcing a full crate rebuild every run.
    println!("cargo:rerun-if-changed=build.rs");
    if binding_path.exists() {
        println!("cargo:rerun-if-changed={}", binding_path.display());
    } else if let Some(parent) = binding_path.parent().filter(|p| p.exists()) {
        println!("cargo:rerun-if-changed={}", parent.display());
    } else if contracts_root.exists() {
        println!("cargo:rerun-if-changed={}", contracts_root.display());
    }
}

fn resolve_paths() -> (PathBuf, PathBuf) {
    let manifest_dir =
        std::env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| env!("CARGO_MANIFEST_DIR").into());
    let contracts_root = Path::new(&manifest_dir).join("..").join("provable-contracts");
    let binding_path = contracts_root.join("contracts").join("pepita").join("binding.yaml");
    (contracts_root, binding_path)
}

fn emit_bindings(bindings: &[Binding]) {
    let mut implemented = 0u32;
    let total = bindings.len() as u32;
    for b in bindings {
        let stem = b.contract.trim_end_matches(".yaml").to_uppercase().replace('-', "_");
        let eq = b.equation.to_uppercase().replace('-', "_");
        println!("cargo:rustc-env=CONTRACT_{stem}_{eq}={}", b.status);
        if b.status == "implemented" {
            implemented += 1;
        }
    }
    println!("cargo:rustc-env=CONTRACT_BINDING_SOURCE=binding.yaml");
    println!("cargo:rustc-env=CONTRACT_TOTAL={total}");
    println!("cargo:rustc-env=CONTRACT_IMPLEMENTED={implemented}");
}

fn main() {
    let (contracts_root, binding_path) = resolve_paths();
    emit_existing_watch_path(&binding_path, &contracts_root);

    if !binding_path.exists() {
        println!("cargo:rustc-env=CONTRACT_BINDING_SOURCE=none");
        return;
    }

    let yaml = std::fs::read_to_string(&binding_path).unwrap_or_else(|err| {
        eprintln!("build.rs: failed to read {}: {err}", binding_path.display());
        process::exit(1);
    });
    let bindings = parse_bindings_yaml(&yaml).unwrap_or_else(|err| {
        eprintln!("build.rs: failed to parse {}: {err}", binding_path.display());
        process::exit(1);
    });
    emit_bindings(&bindings);
}
