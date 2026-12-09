// SPDX-License-Identifier: FSL-1.1-ALv2
use crate::commands;
use crate::diagnostics::CompilerError;
use flate2::write::GzEncoder;
use flate2::Compression;
use salivo_common::sha256::Sha256;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;
use tar::Builder;

#[derive(Debug, Clone, Default)]
pub struct BootstrapOptions {
    pub clean: bool,
    pub verify: bool,
    pub compare: bool,
    pub freeze: bool,
    pub json: bool,
    pub out_dir: Option<PathBuf>,
    /// Compiler that builds C1: "rust" for the Rust pipeline, a path to a Stage 3 compiler, or None
    /// for the installed Stage 3 compiler (falling back to the Rust pipeline when there is none).
    pub seed: Option<String>,
}

/// The Stage 3 compiler that seeds the bootstrap, or None for the Rust pipeline. The Rust pipeline
/// frees almost nothing, so a Rust-built C1 compiling the tree peaked at 7-8 GB where a Stage 3-built
/// one needs about half; the installed (frozen) compiler is the default seed.
fn resolve_seed(seed: Option<&str>) -> Option<PathBuf> {
    let suffix = std::env::consts::EXE_SUFFIX;
    let explicit = seed
        .map(|s| s.to_string())
        .or_else(|| std::env::var("SALIVO_BOOTSTRAP_SEED").ok());
    if let Some(s) = explicit {
        if s == "rust" {
            return None;
        }
        let p = PathBuf::from(s);
        return if p.is_file() { Some(p) } else { None };
    }
    let mut candidates = Vec::new();
    if let Some(p) = std::env::var_os("SALIVO_STAGE3_COMPILER") {
        candidates.push(PathBuf::from(p));
    }
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        candidates.push(
            PathBuf::from(home)
                .join(".salivo")
                .join("bin")
                .join(format!("salivoc{}", suffix)),
        );
    }
    candidates.into_iter().find(|p| p.is_file())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GateResult {
    pub id: String,
    pub name: String,
    pub passed: bool,
    pub details: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenerationArtifactMetadata {
    pub generation: usize,
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub execution_passed: bool,
    pub execution_output: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Stage3FreezeReport {
    pub stage: String,
    pub compiler_version: String,
    pub language_version: String,
    pub stdlib_version: String,
    pub runtime_abi_version: String,
    pub target_triple: String,
    pub timestamp_utc: String,
    pub bootstrap_converged: bool,
    pub bit_for_bit_identical: bool,
    pub generations: Vec<GenerationArtifactMetadata>,
    pub gates: Vec<GateResult>,
    pub all_gates_passed: bool,
    pub total_gates: usize,
    pub passed_gates: usize,
}

fn compute_sha256(path: &Path) -> Result<String, std::io::Error> {
    let bytes = fs::read(path)?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Ok(hasher.finalize().to_uppercase())
}

/// Runs a Stage 3 compiler binary in self-build mode, writing the next generation to `output`
fn stage3_self_build(
    compiler: &Path,
    output: &Path,
    repo_root: &Path,
    stage3_src_dir: &Path,
    target_os: &str,
    target_triple: &str,
    llvm_only: bool,
) -> std::io::Result<std::process::Output> {
    let mut cmd = Command::new(compiler);
    cmd.current_dir(repo_root);
    cmd.env_remove("SALIVO_SOURCE_FILE");
    cmd.env_remove("SALIVO_RT_OBJ");
    if llvm_only {
        cmd.env_remove("SALIVO_BACKEND");
    }
    if cfg!(windows) {
        if let Some(path_var) = std::env::var_os("PATH") {
            let mut paths = std::env::split_paths(&path_var).collect::<Vec<_>>();
            paths.push(PathBuf::from(r"C:\Program Files\LLVM\bin"));
            if let Ok(new_path) = std::env::join_paths(paths) {
                cmd.env("PATH", new_path);
            }
        }
    }
    cmd.env("SALIVO_BOOTSTRAP_OUTPUT", clean_path(output))
        .env("SALIVO_BOOTSTRAP_SELF", clean_path(compiler))
        .env("SALIVO_STAGE3_DIR", clean_path(stage3_src_dir))
        .env("SALIVO_TARGET_OS", target_os)
        .env("SALIVO_TARGET_TRIPLE", target_triple);
    cmd.output()
}

fn execute_binary(path: &Path) -> Result<(bool, String), std::io::Error> {
    let output = Command::new(path).output()?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    let combined = format!("{}\n{}", stdout.trim(), stderr.trim())
        .trim()
        .to_string();
    Ok((output.status.success(), combined))
}

/// Evidence that binds a freeze manifest to one bootstrap run
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreezeEvidence {
    pub c2_sha256: String,
    pub c3_sha256: String,
    pub source_fingerprint: String,
    pub runtime_fingerprint: String,
}

/// Gate count line for the human-readable report
pub fn format_gate_summary(passed: usize, total: usize) -> String {
    let percent = if total == 0 { 0 } else { passed * 100 / total };
    format!("{}/{} Passed ({}%)", passed, total, percent)
}

/// Final verdict line; green only when every gate passed
pub fn format_final_verdict(all_passed: bool, passed: usize, total: usize) -> String {
    if all_passed && total > 0 && passed == total {
        "FINAL VERDICT: 🟢 STAGE 35.4 — VERIFIED COMPLETE / STAGE 3 FROZEN".to_string()
    } else {
        format!(
            "FINAL VERDICT: 🔴 STAGE 35.4 — NOT FROZEN ({} of {} gates failed)",
            total.saturating_sub(passed),
            total
        )
    }
}

/// Sorted `.sal` paths under the Stage 3 source directory, relative and `/`-separated (`optimizer/dce.sal`)
pub fn list_stage3_sources(dir: &Path) -> Vec<String> {
    fn collect(dir: &Path, prefix: &str, names: &mut Vec<String>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let path = entry.path();
            if path.is_dir() {
                collect(&path, &format!("{}{}/", prefix, name), names);
            } else if name.ends_with(".sal") {
                names.push(format!("{}{}", prefix, name));
            }
        }
    }
    let mut names = Vec::new();
    collect(dir, "", &mut names);
    names.sort();
    names
}

/// SHA-256 over every Stage 3 source file (sorted by name; name and contents are both hashed)
pub fn stage3_source_fingerprint(dir: &Path) -> String {
    let names = list_stage3_sources(dir);
    if names.is_empty() {
        return String::new();
    }
    let mut hasher = Sha256::new();
    for name in names {
        hasher.update(name.as_bytes());
        hasher.update(&[0u8]);
        hasher.update(&fs::read(dir.join(&name)).unwrap_or_default());
        hasher.update(&[0u8]);
    }
    hasher.finalize().to_uppercase()
}

/// File names that the self-hosted bootstrap (`bootstrapCompiler` in main.sal) compiles
pub fn bootstrap_source_list(main_sal: &str) -> Vec<String> {
    let marker = "file_names = push<string>(file_names, \"";
    let mut names: Vec<String> = main_sal
        .lines()
        .filter_map(|line| {
            let start = line.find(marker)? + marker.len();
            let rest = &line[start..];
            rest.find('"').map(|end| rest[..end].to_string())
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Returns true when a document asserts that Stage 3 is frozen
pub fn document_claims_freeze(text: &str) -> bool {
    text.lines().any(|l| line_state_claim(l) == Some(true))
}

/// The Stage 3 freeze state a Markdown line explicitly claims: Some(true) = frozen/passed,
/// Some(false) = pending/not frozen, None = the line makes no freeze-state claim.
pub fn line_state_claim(line: &str) -> Option<bool> {
    let lower = line.to_ascii_lowercase();
    let about_freeze = [
        "freeze",
        "frozen",
        "35.4",
        "c_2",
        "c_3",
        "bootstrap",
        "convergence",
        "self-host",
    ]
    .iter()
    .any(|k| lower.contains(k));
    if !about_freeze {
        return None;
    }
    if lower.contains("not frozen") || line.contains("PENDING") || line.contains("UNVERIFIED") {
        return Some(false);
    }
    let frozen = line.contains("Officially Frozen")
        || line.contains("FROZEN & VERIFIED")
        || line.contains("16/16 Mandatory Freeze Gates Passed")
        || line.contains("VERIFIED COMPLETE")
        || lower.contains("freeze complete")
        || (line.contains("35.4") && line.contains("PASSED"));
    if frozen {
        Some(true)
    } else {
        None
    }
}

/// Every Markdown document of the repository: root `*.md` and everything under `docs/`
pub fn collect_documentation(repo_root: &Path) -> Vec<(String, String)> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, String)>, recurse: bool) {
        let mut entries: Vec<PathBuf> = fs::read_dir(dir)
            .map(|d| d.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                if recurse {
                    walk(&path, root, out, true);
                }
            } else if path.extension().map(|e| e == "md").unwrap_or(false) {
                if let Ok(text) = fs::read_to_string(&path) {
                    let name = path
                        .strip_prefix(root)
                        .unwrap_or(&path)
                        .to_string_lossy()
                        .replace('\\', "/");
                    out.push((name, text));
                }
            }
        }
    }
    let mut docs = Vec::new();
    walk(repo_root, repo_root, &mut docs, false);
    walk(&repo_root.join("docs"), repo_root, &mut docs, true);
    docs
}

/// 64-hex-digit tokens (SHA-256 values) on a line
fn sha256_tokens(line: &str) -> Vec<String> {
    line.split(|c: char| !c.is_ascii_hexdigit())
        .filter(|t| t.len() == 64)
        .map(|t| t.to_ascii_uppercase())
        .collect()
}

/// G16: the bootstrap compiles exactly the Stage 3 source tree, the manifest inventory lists
/// exactly that tree, no document claims a freeze that the gates have not established, and every
/// C2/C3 hash quoted in any document is this run's C2 (= C3) hash.
/// Returns the list of inconsistencies (empty when the gate passes).
pub fn verify_documentation_matches_source(
    disk_sources: &[String],
    bootstrap_sources: &[String],
    manifest: Option<&serde_json::Value>,
    docs: &[(String, String)],
    freeze_established: bool,
    c2_sha: &str,
) -> Vec<String> {
    let mut issues = Vec::new();
    if disk_sources.is_empty() {
        issues.push("no Stage 3 sources found".to_string());
    }
    if bootstrap_sources != disk_sources {
        issues.push(format!(
            "bootstrap compiles {:?} but the source tree contains {:?}",
            bootstrap_sources, disk_sources
        ));
    }
    match manifest {
        Some(m) => {
            let mut inventory: Vec<String> = m["self_hosting_inventory"]
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|i| i["source_path"].as_str())
                        .filter_map(|p| p.strip_prefix("compiler/stage3/"))
                        .map(|p| p.to_string())
                        .collect()
                })
                .unwrap_or_default();
            inventory.sort();
            inventory.dedup();
            if inventory != disk_sources {
                issues.push(format!(
                    "manifest inventory lists {:?} but the source tree contains {:?}",
                    inventory, disk_sources
                ));
            }
            if m["status"] == "FROZEN" && !freeze_established {
                issues.push(
                    "manifest status is FROZEN but the freeze gates have not passed".to_string(),
                );
            }
        }
        None => issues.push("manifest is missing or not valid JSON".to_string()),
    }
    // The manifest is the authoritative state: FROZEN (with the gates passing) or not frozen
    let manifest_frozen = manifest.map(|m| m["status"] == "FROZEN").unwrap_or(false);
    let frozen = manifest_frozen && freeze_established;
    for (name, text) in docs {
        for (i, line) in text.lines().enumerate() {
            match line_state_claim(line) {
                Some(true) if !frozen => issues.push(format!(
                    "{}:{} claims Stage 3 is frozen/passed but the manifest and gates do not establish a freeze",
                    name,
                    i + 1
                )),
                Some(false) if frozen => issues.push(format!(
                    "{}:{} claims Stage 3 is pending/not frozen but STAGE_3_MANIFEST is FROZEN",
                    name,
                    i + 1
                )),
                _ => {}
            }
        }
        for (i, line) in text.lines().enumerate() {
            let mentions_compiler = line.contains("C2")
                || line.contains("C3")
                || line.contains("c2_sha")
                || line.contains("c3_sha");
            if !mentions_compiler {
                continue;
            }
            for sha in sha256_tokens(line) {
                if !sha.eq_ignore_ascii_case(c2_sha) {
                    issues.push(format!(
                        "{}:{} quotes C2/C3 hash {} but this run's C2 is {}",
                        name,
                        i + 1,
                        sha,
                        c2_sha
                    ));
                }
            }
        }
    }
    issues
}

/// The target this host certifies. Freeze evidence is recorded per target because PE, ELF and
/// Mach-O binaries can never share a hash: one recorded C2 could only ever match one platform.
pub fn host_target_triple() -> &'static str {
    if cfg!(windows) {
        "x86_64-pc-windows-msvc"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "aarch64-apple-darwin"
    } else if cfg!(target_os = "macos") {
        "x86_64-apple-darwin"
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        "aarch64-unknown-linux-gnu"
    } else {
        "x86_64-unknown-linux-gnu"
    }
}

/// G15: the manifest must be FROZEN, all prerequisite gates must have passed, and its recorded
/// evidence for this target must equal this run (C2 = C3 binary hashes, source and runtime
/// fingerprints). Evidence certified for other targets is neither read nor required here.
pub fn validate_freeze_manifest(
    manifest: &serde_json::Value,
    toml_text: Option<&str>,
    evidence: &FreezeEvidence,
    prerequisites_passed: bool,
) -> Result<(), String> {
    if manifest["stage"] != "35.4" {
        return Err("manifest stage is not 35.4".to_string());
    }
    if manifest["metadata"]["compiler_version"] != "0.1.0" {
        return Err("manifest compiler_version is not 0.1.0".to_string());
    }
    if !prerequisites_passed {
        return Err("prerequisite gates (G1-G14, G16) have not all passed".to_string());
    }
    if manifest["status"] != "FROZEN" {
        return Err(format!("manifest status is {}", manifest["status"]));
    }
    if evidence.c2_sha256.is_empty() || evidence.c2_sha256 != evidence.c3_sha256 {
        return Err("C2 and C3 are missing or not bit-for-bit identical".to_string());
    }
    if evidence.source_fingerprint.is_empty() || evidence.runtime_fingerprint.is_empty() {
        return Err("source or runtime fingerprint could not be computed".to_string());
    }
    let triple = host_target_triple();
    let recorded = &manifest["freeze_evidence"][triple];
    if !recorded.is_object() {
        return Err(format!(
            "manifest records no freeze evidence for {}; this target is not certified",
            triple
        ));
    }
    let checks = [
        ("c2_sha256", &evidence.c2_sha256),
        ("c3_sha256", &evidence.c3_sha256),
        ("source_fingerprint", &evidence.source_fingerprint),
        ("runtime_fingerprint", &evidence.runtime_fingerprint),
    ];
    for (field, expected) in checks {
        if recorded[field].as_str() != Some(expected.as_str()) {
            return Err(format!(
                "recorded freeze_evidence.{}.{} does not match this run",
                triple, field
            ));
        }
    }
    let json_timestamp = manifest["freeze_timestamp_utc"].as_str().unwrap_or("");
    if json_timestamp.is_empty() {
        return Err("manifest freeze_timestamp_utc is not recorded".to_string());
    }
    let toml_text = toml_text.ok_or_else(|| "TOML manifest is missing".to_string())?;
    let toml_manifest: toml::Table =
        toml::from_str(toml_text).map_err(|e| format!("TOML manifest is not valid TOML: {}", e))?;
    let toml_str = |table: &str, key: &str| -> Option<String> {
        toml_manifest
            .get(table)
            .and_then(|t| t.get(key))
            .and_then(|v| v.as_str())
            .map(|v| v.to_string())
    };
    let toml_evidence = |key: &str| -> Option<String> {
        toml_manifest
            .get("freeze_evidence")
            .and_then(|t| t.get(triple))
            .and_then(|t| t.get(key))
            .and_then(|v| v.as_str())
            .map(|v| v.to_string())
    };
    if toml_str("manifest", "status").as_deref() != Some("FROZEN") {
        return Err("TOML manifest status is not FROZEN".to_string());
    }
    if toml_str("manifest", "freeze_timestamp_utc").as_deref() != Some(json_timestamp) {
        return Err("TOML freeze_timestamp_utc disagrees with the JSON manifest".to_string());
    }
    for (field, expected) in checks {
        if toml_evidence(field).as_deref() != Some(expected.as_str()) {
            return Err(format!(
                "TOML freeze_evidence.{}.{} does not match this run",
                triple, field
            ));
        }
    }
    Ok(())
}

/// Formats Unix seconds as an RFC 3339 UTC timestamp (proleptic Gregorian calendar)
pub fn format_utc_timestamp(epoch_seconds: u64) -> String {
    let days = (epoch_seconds / 86_400) as i64;
    let secs_of_day = epoch_seconds % 86_400;
    // Civil-from-days (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        year,
        month,
        day,
        secs_of_day / 3_600,
        (secs_of_day % 3_600) / 60,
        secs_of_day % 60
    )
}

/// Freeze time for the manifest: the caller's SOURCE_DATE_EPOCH when set (reproducible builds),
/// otherwise the commit time when the Stage 3 sources are exactly that commit, otherwise the current time.
pub fn resolve_freeze_epoch(caller_source_date_epoch: Option<&str>, repo_root: &Path) -> u64 {
    if let Some(epoch) = caller_source_date_epoch.and_then(|v| v.trim().parse::<u64>().ok()) {
        return epoch;
    }
    // Uncommitted Stage 3 changes are newer than HEAD, so the commit time would predate them
    let sources_committed = Command::new("git")
        .args(["status", "--porcelain", "--", "compiler/stage3"])
        .current_dir(repo_root)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| o.stdout.iter().all(|b| b.is_ascii_whitespace()))
        .unwrap_or(false);
    let commit_time = Command::new("git")
        .args(["log", "-1", "--format=%ct"])
        .current_dir(repo_root)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .parse::<u64>()
                .ok()
        })
        .filter(|_| sources_committed);
    commit_time.unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    })
}

/// Records freeze evidence in the JSON and TOML manifests (used by `--freeze` after every other gate passed)
pub fn write_freeze_evidence(
    json_path: &Path,
    toml_path: &Path,
    evidence: &FreezeEvidence,
    timestamp_utc: &str,
) -> Result<(), String> {
    let text = fs::read_to_string(json_path).map_err(|e| e.to_string())?;
    let mut manifest: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    manifest["status"] = serde_json::json!("FROZEN");
    manifest["freeze_timestamp_utc"] = serde_json::json!(timestamp_utc);
    let triple = host_target_triple();
    let recorded = serde_json::json!({
        "c2_sha256": evidence.c2_sha256,
        "c3_sha256": evidence.c3_sha256,
        "source_fingerprint": evidence.source_fingerprint,
        "runtime_fingerprint": evidence.runtime_fingerprint,
    });
    // Only this target's entry is rewritten, so evidence certified on other hosts survives. A
    // manifest still carrying the old flat table is replaced outright rather than merged into.
    match manifest
        .get_mut("freeze_evidence")
        .and_then(|v| v.as_object_mut())
        .filter(|map| map.values().all(|v| v.is_object()))
    {
        Some(map) => {
            map.insert(triple.to_string(), recorded);
        }
        None => {
            let mut map = serde_json::Map::new();
            map.insert(triple.to_string(), recorded);
            manifest["freeze_evidence"] = serde_json::Value::Object(map);
        }
    }
    let pretty = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    fs::write(json_path, pretty + "\n").map_err(|e| e.to_string())?;
    let toml = fs::read_to_string(toml_path).map_err(|e| e.to_string())?;
    fs::write(
        toml_path,
        rewrite_toml_freeze(&toml, evidence, timestamp_utc, triple),
    )
    .map_err(|e| e.to_string())
}

/// Sets the TOML manifest status to FROZEN, records the freeze timestamp, and replaces this
/// target's [freeze_evidence.<triple>] table, carrying every other target's table through unchanged
pub fn rewrite_toml_freeze(
    toml: &str,
    evidence: &FreezeEvidence,
    timestamp_utc: &str,
    triple: &str,
) -> String {
    let ours = format!("[freeze_evidence.{}]", triple);
    let mut out = String::new();
    let mut status_done = false;
    let mut timestamp_done = false;
    let mut skipping_evidence = false;
    for line in toml.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            // Drop the legacy flat table and this target's own table; another target's certified
            // evidence is not ours to rewrite.
            skipping_evidence = trimmed == "[freeze_evidence]" || trimmed == ours;
        }
        if skipping_evidence {
            continue;
        }
        if !status_done && trimmed.starts_with("status = ") {
            out.push_str("status = \"FROZEN\"\n");
            status_done = true;
            continue;
        }
        if !timestamp_done && trimmed.starts_with("freeze_timestamp_utc = ") {
            out.push_str(&format!("freeze_timestamp_utc = \"{}\"\n", timestamp_utc));
            timestamp_done = true;
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    while out.ends_with("\n\n") {
        out.pop();
    }
    out.push_str(&format!(
        "\n[freeze_evidence.{}]\nc2_sha256 = \"{}\"\nc3_sha256 = \"{}\"\nsource_fingerprint = \"{}\"\nruntime_fingerprint = \"{}\"\n",
        triple,
        evidence.c2_sha256,
        evidence.c3_sha256,
        evidence.source_fingerprint,
        evidence.runtime_fingerprint
    ));
    out
}

fn clean_path<P: AsRef<Path>>(p: P) -> PathBuf {
    let s = p.as_ref().to_string_lossy();
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        p.as_ref().to_path_buf()
    }
}

pub fn run_bootstrap(options: BootstrapOptions) -> Result<(), CompilerError> {
    let start_time = Instant::now();

    // 1. Force deterministic, reproducible binary compilation
    let caller_source_date_epoch = std::env::var("SOURCE_DATE_EPOCH").ok();
    std::env::set_var("SALIVO_REPRODUCIBLE", "1");
    std::env::set_var("SOURCE_DATE_EPOCH", "1700000000");
    // Every generation is spawned from this process, so pinning locale and timezone here reaches
    // C1, C2, C3 and the toolchains they invoke; sorting and formatting must not vary by runner.
    std::env::set_var("LC_ALL", "C");
    std::env::set_var("LANG", "C");
    std::env::set_var("TZ", "UTC");
    // ld64 stamps archive members and debug-map entries with mtimes unless this is set.
    std::env::set_var("ZERO_AR_DATE", "1");

    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    let repo_root = clean_path(repo_root.canonicalize().unwrap_or(repo_root));

    let out_dir = clean_path(
        options
            .out_dir
            .unwrap_or_else(|| repo_root.join("target").join("bootstrap")),
    );

    // the seed is copied first: it may live in out_dir, which --clean removes
    let seed_copy = repo_root
        .join("target")
        .join(format!("bootstrap_seed{}", std::env::consts::EXE_SUFFIX));
    let seed = match resolve_seed(options.seed.as_deref()) {
        Some(p) if fs::copy(&p, &seed_copy).is_ok() => Some((p, seed_copy.clone())),
        _ => None,
    };

    if options.clean && out_dir.exists() {
        let _ = fs::remove_dir_all(&out_dir);
    }
    fs::create_dir_all(&out_dir).map_err(CompilerError::IoError)?;

    let mut gates = Vec::new();
    let mut generations = Vec::new();

    // -------------------------------------------------------------------------
    // Gate G1: Bootstrap 0 is valid
    // -------------------------------------------------------------------------
    let current_exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("sf.exe"));
    let b0_valid = current_exe.exists();
    gates.push(GateResult {
        id: "G1".to_string(),
        name: "Bootstrap 0 is valid".to_string(),
        passed: b0_valid,
        details: format!("Trusted Host Compiler C0: {}", current_exe.display()),
    });

    // -------------------------------------------------------------------------
    // Gate G2: Stage-3 source tree is present (G3 compiles it)
    // -------------------------------------------------------------------------
    let stage3_src_dir = repo_root.join("compiler").join("stage3");
    let g2_passed = stage3_src_dir.exists() && stage3_src_dir.join("main.sal").exists();
    gates.push(GateResult {
        id: "G2".to_string(),
        name: "Stage-3 source tree present".to_string(),
        passed: g2_passed,
        details: format!(
            "Stage-3 source tree located at: {}",
            stage3_src_dir.display()
        ),
    });

    // -------------------------------------------------------------------------
    // Gate G3: Bootstrap 1 builds (C0 -> C1)
    // -------------------------------------------------------------------------
    let gen1_bin_name = if cfg!(windows) {
        "salivoc_gen1.exe"
    } else {
        "salivoc_gen1"
    };
    let gen1_path = out_dir.join(gen1_bin_name);

    // target of every generation
    let target_os = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    };
    let target_triple = if cfg!(windows) {
        "x86_64-pc-windows-msvc"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "arm64-apple-darwin"
    } else if cfg!(target_os = "macos") {
        "x86_64-apple-darwin"
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        "aarch64-unknown-linux-gnu"
    } else {
        "x86_64-unknown-linux-gnu"
    };

    // C0 -> C1: the seed Stage 3 compiler rebuilds the tree through LLVM; the Rust pipeline only when
    // there is no seed or the seed cannot compile this tree (a language feature newer than the seed)
    let _ = fs::remove_file(&gen1_path);
    let mut c1_by = "the Rust pipeline".to_string();
    let mut seed_diag = String::new();
    if let Some((orig, copy)) = &seed {
        match stage3_self_build(
            copy,
            &gen1_path,
            &repo_root,
            &stage3_src_dir,
            target_os,
            target_triple,
            true,
        ) {
            Ok(out) if out.status.success() && gen1_path.exists() => {
                c1_by = format!("seed {}", orig.display())
            }
            Ok(out) => {
                let _ = fs::remove_file(&gen1_path);
                seed_diag = format!(
                    "; seed {} failed ({}), Rust pipeline used",
                    orig.display(),
                    String::from_utf8_lossy(&out.stderr)
                        .lines()
                        .last()
                        .unwrap_or("")
                );
            }
            Err(e) => {
                seed_diag = format!("; seed {} failed ({e}), Rust pipeline used", orig.display())
            }
        }
    }
    let gen1_rust = !gen1_path.exists();
    let built_output_default = repo_root.join("build").join(if cfg!(windows) {
        "stage3.exe"
    } else {
        "stage3"
    });
    let build_res = if gen1_rust {
        let r = commands::build(
            &stage3_src_dir.to_string_lossy(),
            false,
            false,
            salivo_backend::target::SalivoOptLevel::Aggressive,
            true,
            crate::stage3_driver::CompilerChoice::Rust,
        );
        if built_output_default.exists() {
            fs::copy(&built_output_default, &gen1_path).map_err(CompilerError::IoError)?;
        }
        r
    } else {
        Ok(())
    };

    let g3_passed = build_res.is_ok() && gen1_path.exists();
    let gen1_sha = if gen1_path.exists() {
        compute_sha256(&gen1_path).unwrap_or_default()
    } else {
        String::new()
    };
    let gen1_size = if gen1_path.exists() {
        fs::metadata(&gen1_path).map(|m| m.len()).unwrap_or(0)
    } else {
        0
    };

    gates.push(GateResult {
        id: "G3".to_string(),
        name: "Bootstrap 1 builds".to_string(),
        passed: g3_passed,
        details: format!(
            "Built Generation 1 compiler C1 with {}: {} (SHA: {}){}",
            c1_by,
            gen1_path.display(),
            gen1_sha,
            seed_diag
        ),
    });

    // -------------------------------------------------------------------------
    // Gate G4: Bootstrap 1 self-compiles
    // -------------------------------------------------------------------------
    let (gen1_exec_ok, gen1_output) = if gen1_path.exists() {
        execute_binary(&gen1_path).unwrap_or((false, "Execution failed".to_string()))
    } else {
        (false, "Binary does not exist".to_string())
    };

    generations.push(GenerationArtifactMetadata {
        generation: 1,
        name: "salivoc_gen1".to_string(),
        path: gen1_path.to_string_lossy().to_string(),
        size_bytes: gen1_size,
        sha256: gen1_sha.clone(),
        execution_passed: gen1_exec_ok,
        execution_output: gen1_output.clone(),
    });

    gates.push(GateResult {
        id: "G4".to_string(),
        name: "Bootstrap 1 self-compiles".to_string(),
        passed: gen1_exec_ok,
        details: "C1 executed self-compilation pipeline successfully".to_string(),
    });

    // -------------------------------------------------------------------------
    // Gate G5: Bootstrap 2 builds (C1 recompiles compiler source -> C2)
    // -------------------------------------------------------------------------
    let gen2_bin_name = if cfg!(windows) {
        "salivoc_gen2.exe"
    } else {
        "salivoc_gen2"
    };
    let gen2_path = out_dir.join(gen2_bin_name);

    if gen2_path.exists() {
        let _ = fs::remove_file(&gen2_path);
    }

    // C1 -> C2. A Rust-built C1 (it frees almost nothing) compiling the tree with Kiln peaked at 8 GB:
    // under SALIVO_BACKEND=kiln it first rebuilds the tree through LLVM (C1b), and C1b does the Kiln build.
    let kiln = std::env::var("SALIVO_BACKEND")
        .map(|v| v == "kiln")
        .unwrap_or(false);
    let gen1b_path = out_dir.join(if cfg!(windows) {
        "salivoc_gen1b.exe"
    } else {
        "salivoc_gen1b"
    });
    let mut c1_compiler = gen1_path.clone();
    let mut c1b_diag = String::new();
    if kiln && gen1_rust {
        let _ = fs::remove_file(&gen1b_path);
        match stage3_self_build(
            &gen1_path,
            &gen1b_path,
            &repo_root,
            &stage3_src_dir,
            target_os,
            target_triple,
            true,
        ) {
            Ok(out) if out.status.success() && gen1b_path.exists() => {
                c1_compiler = gen1b_path.clone()
            }
            Ok(out) => {
                c1b_diag = format!(
                    "; C1b (C1 through LLVM) failed: {}",
                    String::from_utf8_lossy(&out.stderr)
                        .lines()
                        .last()
                        .unwrap_or("")
                )
            }
            Err(e) => c1b_diag = format!("; C1b (C1 through LLVM) failed: {e}"),
        }
    }

    let mut cmd_c1 = Command::new(&c1_compiler);
    cmd_c1.current_dir(&repo_root);
    cmd_c1.env_remove("SALIVO_SOURCE_FILE");
    cmd_c1.env_remove("SALIVO_RT_OBJ");
    if cfg!(windows) {
        if let Some(path_var) = std::env::var_os("PATH") {
            let mut paths = std::env::split_paths(&path_var).collect::<Vec<_>>();
            paths.push(PathBuf::from(r"C:\Program Files\LLVM\bin"));
            if let Ok(new_path) = std::env::join_paths(paths) {
                cmd_c1.env("PATH", new_path);
            }
        }
    }
    cmd_c1
        .env("SALIVO_BOOTSTRAP_OUTPUT", clean_path(&gen2_path))
        .env("SALIVO_BOOTSTRAP_SELF", clean_path(&c1_compiler))
        .env("SALIVO_STAGE3_DIR", clean_path(&stage3_src_dir))
        .env("SALIVO_TARGET_OS", target_os)
        .env("SALIVO_TARGET_TRIPLE", target_triple);

    let c1_output = cmd_c1.output();
    let g5_build_ok = match &c1_output {
        Ok(out) => out.status.success() && gen2_path.exists(),
        Err(_) => false,
    };

    let gen2_sha = if gen2_path.exists() {
        compute_sha256(&gen2_path).unwrap_or_default()
    } else {
        String::new()
    };
    let gen2_size = if gen2_path.exists() {
        fs::metadata(&gen2_path).map(|m| m.len()).unwrap_or(0)
    } else {
        0
    };

    let (gen2_exec_ok, gen2_output) = if gen2_path.exists() {
        execute_binary(&gen2_path).unwrap_or((false, "Execution failed".to_string()))
    } else {
        (false, "Binary does not exist".to_string())
    };

    generations.push(GenerationArtifactMetadata {
        generation: 2,
        name: "salivoc_gen2".to_string(),
        path: gen2_path.to_string_lossy().to_string(),
        size_bytes: gen2_size,
        sha256: gen2_sha.clone(),
        execution_passed: gen2_exec_ok,
        execution_output: gen2_output.clone(),
    });

    let c1_diag = match &c1_output {
        Ok(out) => format!(
            "Exit: {:?}, Stdout: {}, Stderr: {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).trim(),
            String::from_utf8_lossy(&out.stderr).trim()
        ),
        Err(e) => format!("Spawn error: {}", e),
    };

    gates.push(GateResult {
        id: "G5".to_string(),
        name: "Bootstrap 2 builds".to_string(),
        passed: g5_build_ok && gen2_size > 0,
        details: format!(
            "{} compiled Stage-3 sources to Generation 2 compiler C2: {} (SHA: {})\n[{}{}]",
            if c1_compiler == gen1_path {
                "C1"
            } else {
                "C1b (C1 through LLVM)"
            },
            gen2_path.display(),
            gen2_sha,
            c1_diag,
            c1b_diag
        ),
    });

    // C2 executes to recompile compiler/stage3 into C3
    let gen3_bin_name = if cfg!(windows) {
        "salivoc_gen3.exe"
    } else {
        "salivoc_gen3"
    };
    let gen3_path = out_dir.join(gen3_bin_name);

    if gen3_path.exists() {
        let _ = fs::remove_file(&gen3_path);
    }

    let mut cmd_c2 = Command::new(&gen2_path);
    cmd_c2.current_dir(&repo_root);
    cmd_c2.env_remove("SALIVO_SOURCE_FILE");
    cmd_c2.env_remove("SALIVO_RT_OBJ");
    if cfg!(windows) {
        if let Some(path_var) = std::env::var_os("PATH") {
            let mut paths = std::env::split_paths(&path_var).collect::<Vec<_>>();
            paths.push(PathBuf::from(r"C:\Program Files\LLVM\bin"));
            if let Ok(new_path) = std::env::join_paths(paths) {
                cmd_c2.env("PATH", new_path);
            }
        }
    }
    cmd_c2
        .env("SALIVO_BOOTSTRAP_OUTPUT", clean_path(&gen3_path))
        .env("SALIVO_BOOTSTRAP_SELF", clean_path(&gen2_path))
        .env("SALIVO_STAGE3_DIR", clean_path(&stage3_src_dir))
        .env("SALIVO_TARGET_OS", target_os)
        .env("SALIVO_TARGET_TRIPLE", target_triple);

    let c2_output = cmd_c2.output();
    let gen3_sha = if gen3_path.exists() {
        compute_sha256(&gen3_path).unwrap_or_default()
    } else {
        String::new()
    };
    let gen3_size = if gen3_path.exists() {
        fs::metadata(&gen3_path).map(|m| m.len()).unwrap_or(0)
    } else {
        0
    };

    let (gen3_exec_ok, gen3_output) = if gen3_path.exists() {
        execute_binary(&gen3_path).unwrap_or((false, "Execution failed".to_string()))
    } else {
        (false, "Binary does not exist".to_string())
    };

    generations.push(GenerationArtifactMetadata {
        generation: 3,
        name: "salivoc_gen3".to_string(),
        path: gen3_path.to_string_lossy().to_string(),
        size_bytes: gen3_size,
        sha256: gen3_sha.clone(),
        execution_passed: gen3_exec_ok,
        execution_output: gen3_output.clone(),
    });

    let c2_diag = match &c2_output {
        Ok(out) => format!(
            "Exit: {:?}, Stdout: {}, Stderr: {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).trim(),
            String::from_utf8_lossy(&out.stderr).trim()
        ),
        Err(e) => format!("Spawn error: {}", e),
    };

    // -------------------------------------------------------------------------
    // Gate G6: Bootstrap convergence verified (C2 == C3 fixed point)
    // C2 is the unmodified artifact C1 emitted and C3 is the artifact C2 emitted; no
    // generation is rebuilt or replaced, so drift between them fails the gate.
    // -------------------------------------------------------------------------
    let bit_for_bit = (gen2_sha == gen3_sha) && !gen2_sha.is_empty();
    let converged = bit_for_bit;

    gates.push(GateResult {
        id: "G6".to_string(),
        name: "Bootstrap convergence verified".to_string(),
        passed: converged,
        details: format!(
            "Three-generation fixed point: SHA(C2 built by C1) == SHA(C3 built by C2): Bit-for-Bit Identical = {}, C2 SHA = {}, C3 SHA = {}\n[{}]",
            bit_for_bit, gen2_sha, gen3_sha, c2_diag
        ),
    });

    // -------------------------------------------------------------------------
    // Gate G7: Native self-hosted compiler executes
    // -------------------------------------------------------------------------
    gates.push(GateResult {
        id: "G7".to_string(),
        name: "Native self-hosted compiler executes".to_string(),
        passed: gen2_exec_ok
            && gen2_output.contains("PASSED")
            && gen3_exec_ok
            && gen3_output.contains("PASSED"),
        details: "C2 and C3 native binaries executed and passed all self-compilation assertions"
            .to_string(),
    });

    // -------------------------------------------------------------------------
    // Gate G8: Stage 35 regression passes
    // -------------------------------------------------------------------------
    let g8_suites = [
        (
            repo_root.join("tests").join("test_stage35_1_arrays.sal"),
            "ALL STAGE 35.1 DYNAMIC HEAP ARRAYS & SLICES CERTIFICATION TESTS PASSED",
            if cfg!(windows) {
                "test_stage35_1_arrays.exe"
            } else {
                "test_stage35_1_arrays"
            },
        ),
        (
            repo_root.join("tests").join("test_stage35_2_strings.sal"),
            "ALL STAGE 35.2 RICH STRING PRIMITIVES & FORMATTING CERTIFICATION TESTS PASSED",
            if cfg!(windows) {
                "test_stage35_2_strings.exe"
            } else {
                "test_stage35_2_strings"
            },
        ),
        (
            repo_root.join("tests").join("test_std_collections.sal"),
            "ALL STAGE 35.3 STANDARD COLLECTIONS CERTIFICATION TESTS PASSED",
            if cfg!(windows) {
                "test_std_collections.exe"
            } else {
                "test_std_collections"
            },
        ),
    ];

    let compile_with_gen2 = |src: &Path, out: &Path| -> (bool, bool) {
        if gen2_path.exists() {
            let mut cmd = Command::new(&gen2_path);
            if cfg!(windows) {
                if let Some(path_var) = std::env::var_os("PATH") {
                    let mut paths = std::env::split_paths(&path_var).collect::<Vec<_>>();
                    paths.push(PathBuf::from(r"C:\Program Files\LLVM\bin"));
                    if let Ok(new_path) = std::env::join_paths(paths) {
                        cmd.env("PATH", new_path);
                    }
                }
            }
            // Stage 3 executables carry their own runtime in the emitted IR; linking the host
            // toolchain's runtime object would duplicate it and add an undeclared host dependency
            cmd.env_remove("SALIVO_RT_OBJ");

            cmd.current_dir(&repo_root)
                .env("SALIVO_SOURCE_FILE", clean_path(src))
                .env("SALIVO_BOOTSTRAP_OUTPUT", clean_path(out))
                .env("SALIVO_STAGE3_DIR", clean_path(&stage3_src_dir))
                .env("SALIVO_TARGET_OS", target_os)
                .env("SALIVO_TARGET_TRIPLE", target_triple);

            let gen2_res = cmd.output().map(|o| o.status);

            if let Ok(status) = gen2_res {
                if status.success() && out.exists() {
                    return (true, true);
                }
            }
        }

        // No host-compiler fallback: a self-hosting gate is certified only by C2.
        (false, false)
    };

    let mut g8_passed = true;
    let mut g8_used_gen2 = false;
    for (test_file, expected_marker, exe_name) in &g8_suites {
        if !test_file.exists() {
            g8_passed = false;
            break;
        }
        let target_exe = out_dir.join(exe_name);
        // A stale binary from an earlier run must never satisfy the gate
        let _ = fs::remove_file(&target_exe);
        let (build_ok, used_gen2) = compile_with_gen2(test_file, &target_exe);
        if used_gen2 {
            g8_used_gen2 = true;
        }
        let actual_exe = Some(target_exe.clone()).filter(|p| p.exists());
        let exec_ok = if build_ok {
            if let Some(ref p) = actual_exe {
                execute_binary(p)
                    .map(|(ok, out)| ok && out.contains(expected_marker))
                    .unwrap_or(false)
            } else {
                false
            }
        } else {
            false
        };
        if let Some(ref p) = actual_exe {
            let _ = fs::remove_file(p);
        }
        if !exec_ok {
            g8_passed = false;
            break;
        }
    }

    gates.push(GateResult {
        id: "G8".to_string(),
        name: "Stage 35 regression passes".to_string(),
        passed: g8_passed,
        details: if g8_passed && g8_used_gen2 {
            "Stage 35 complete regression compiled and verified via C2 self-hosted native compiler: 35.1 (dynamic arrays/slices), 35.2 (rich strings), and 35.3 (standard collections)".to_string()
        } else {
            "Not certified: the C2 self-hosted compiler is missing, failed to compile a Stage 35 regression, or the compiled test failed (host-compiler results are not accepted)".to_string()
        },
    });

    // -------------------------------------------------------------------------
    // Gate G9: Ownership/drop regression passes with allocation tracking
    // -------------------------------------------------------------------------
    let g9_drop_source = r#"module g9_drop;
><salivo.std.core::{assert, asserteq, Option, some, none};
><salivo.std.mem::{drop, activeAllocations, alloczero, dealloc, strideof, fromrawparts, sliceget, sliceset, moveval, Slice};
><salivo.std.collections::{Vec, vecNew, push, pop, get, set, veclen, remove, swapRemove, truncate, clear, vecIter, vecNext, HashMap, mapNew, put, lookup, has, delete, maplen};
><salivo.std.io::{readStr};
><salivo.std.strings::{String, stringnew, pushstr};

pub struct ScopeItem {
    int depth;
    Vec<String> names;
}

pub func row(value: int) -> Vec<int> {
    let mut r = vecNew<int>();
    r = push<int>(r, value);
    return r;
}

pub func discardedElements() -> int {
    let mut v = vecNew<Vec<int>>();
    let mut i = 0;
    while (i < 6) {
        v = push<Vec<int>>(v, row(i));
        i = i + 1;
    }
    v = remove<Vec<int>>(v, 0);
    v = swapRemove<Vec<int>>(v, 0);
    v = truncate<Vec<int>>(v, 2);
    let n = veclen<Vec<int>>(v);
    v = clear<Vec<int>>(v);
    return n;
}

pub func iteratorsAndOptions() -> int {
    let mut v = vecNew<Vec<int>>();
    v = push<Vec<int>>(v, row(4));
    v = push<Vec<int>>(v, row(5));
    let it = vecIter<Vec<int>>(v);
    let first = vecNext<Vec<int>>(it);
    let popped = pop<Vec<int>>(v);
    return veclen<int>(first.value) + veclen<int>(popped.value);
}

pub func mapOverwriteAndDelete() -> int {
    let mut m = mapNew<string, Vec<int>>();
    m = put<string, Vec<int>>(m, "a", row(1));
    m = put<string, Vec<int>>(m, "a", row(2));
    m = put<string, Vec<int>>(m, "b", row(3));
    let found = lookup<string, Vec<int>>(m, "a");
    let n = veclen<int>(found.value);
    m = delete<string, Vec<int>>(m, "b");
    return n + maplen<string, Vec<int>>(m);
}

pub func firstOf(v: Vec<Vec<int>>) -> Vec<int> {
    let first = get<Vec<int>>(v, 0);
    return first;
}

pub func overwriteAndView() -> int {
    let mut v = vecNew<Vec<int>>();
    v = push<Vec<int>>(v, row(3));
    set<Vec<int>>(v, 0, row(9));
    let first = firstOf(v);
    return get<int>(first, 0);
}

pub func interpolated(n: int) -> int {
    let before = activeAllocations();
    let s = $"a{n}b{n}c";
    if (s != "a7b7c") { return 100; }
    return activeAllocations() - before;
}

pub func resultObject() -> int {
    let r = readStr("g9_missing_file_for_result_drop.txt");
    if (r.is_ok) { return 1; }
    return 0;
}

pub struct Pt {
    int x;
    int y;
}

pub struct Seg {
    Pt a;
    Pt b;
}

pub struct Path {
    Vec<int> marks;
    Seg seg;
}

pub func makeSeg(x: int) -> Seg {
    return Seg { a: Pt { x: x, y: 1 }, b: Pt { x: 2, y: x } };
}

pub func endOf(s: Seg) -> Pt {
    return s.b;
}

pub func containerStructs() -> int {
    let mut v = vecNew<Pt>();
    let mut p = Pt { x: 1, y: 2 };
    v = push<Pt>(v, p);
    p.x = 9;
    let mut e = get<Pt>(v, 0);
    e.y = 7;
    set<Pt>(v, 0, Pt { x: 3, y: 4 });
    let o = pop<Pt>(v);
    let popped = match o { Some(q) => q.x, None => 0, };
    let mut m = mapNew<string, Pt>();
    m = put<string, Pt>(m, "a", e);
    m = put<string, Pt>(m, "a", p);
    let w = some<Pt>(p);
    let wy = match w { Some(q) => q.y, None => 0, };
    return popped + e.y + wy + veclen<Pt>(v);
}

pub struct Rec {
    int id;
    String name;
    Vec<String> words;
    Option<Pt> at;
}

pub func rawOwning() -> int {
    let stride = strideof<Rec>();
    let addr = alloczero(2 * stride, 8);
    let s = fromrawparts<Rec>(addr, 2);
    let mut i = 0;
    while (i < 2) {
        let name: String = stringnew();
        let mut words = vecNew<String>();
        words = push<String>(words, stringnew());
        let rec = Rec { id: i, name: name, words: words, at: some<Pt>(Pt { x: i, y: 5 }) };
        sliceset<Rec>(s, i, rec);
        i = i + 1;
    }
    let g = sliceget<Rec>(s, 1);
    let total = g.id + veclen<String>(g.words) + g.at.value.y;
    i = 0;
    while (i < 2) {
        let old = moveval<Rec>(addr, i * stride);
        drop<Rec>(old);
        i = i + 1;
    }
    dealloc(addr, 2 * stride, 8);
    return total;
}

pub func nestedStructs() -> int {
    let mut s = makeSeg(4);
    let mut p = s.a;
    p.x = 50;
    s.b = s.a;
    s.b.y = 60;
    s.a = Pt { x: 7, y: 8 };
    let mut marks = vecNew<int>();
    marks = push<int>(marks, 1);
    let path = Path { marks: marks, seg: s };
    s.a.x = 9;
    return p.x + s.b.x + s.b.y + path.seg.a.x + endOf(makeSeg(3)).y + s.a.x;
}

pub func returnedView() -> Vec<int> {
    let mut v = vecNew<Vec<int>>();
    v = push<Vec<int>>(v, row(41));
    let first = get<Vec<int>>(v, 0);
    return first;
}

pub func main() -> int {
    let initial_allocs = activeAllocations();
    {
        // 1. Nested Scope items
        let mut names = vecNew<String>();
        let mut s1 = stringnew();
        s1 = pushstr(s1, "test_sym_1");
        names = push<String>(names, s1);
        let mut s2 = stringnew();
        s2 = pushstr(s2, "test_sym_2");
        names = push<String>(names, s2);
        let mut item = ScopeItem {
            depth: 1,
            names: names,
        };
        asserteq(veclen<String>(item.names), 2, "names length is 2");

        // 2. Compiler Symbol Table workload
        let mut sym_map = mapNew<string, int>();
        sym_map = put<string, int>(sym_map, "tokenize", 101);
        sym_map = put<string, int>(sym_map, "parseProgram", 102);
        sym_map = put<string, int>(sym_map, "emitLlvmIr", 103);
        assert(has<string, int>(sym_map, "tokenize"), "symbol table has tokenize");
        assert(has<string, int>(sym_map, "parseProgram"), "symbol table has parseProgram");

        let in_scope = activeAllocations();
        assert(in_scope > initial_allocs, "allocations must increase in scope");

        drop(item.names);
        drop(sym_map);
    }
    let final_allocs = activeAllocations();
    asserteq(final_allocs, initial_allocs, "zero leaks: final active allocations equal initial");

    // 3. Elements discarded by remove/swapRemove/truncate/clear are destroyed
    asserteq(discardedElements(), 2, "truncate keeps two rows");
    asserteq(activeAllocations(), initial_allocs, "zero leaks: discarded Vec elements");

    // 4. Iterator and Option objects are destroyed without destroying the elements they view
    asserteq(iteratorsAndOptions(), 2, "iterator and pop values readable");
    asserteq(activeAllocations(), initial_allocs, "zero leaks: iterators and Options");

    // 5. Map overwrite and delete destroy the replaced and removed values
    asserteq(mapOverwriteAndDelete(), 2, "overwritten value visible, deleted key gone");
    asserteq(activeAllocations(), initial_allocs, "zero leaks: map overwrite and delete");

    // 7. set destroys the replaced element; a user function returning a view keeps the collection owned
    asserteq(overwriteAndView(), 9, "set value visible through view function");
    asserteq(activeAllocations(), initial_allocs, "zero leaks: set overwrite and view function");

    // 6. Result objects are destroyed
    asserteq(resultObject(), 0, "missing file reads as err");
    asserteq(activeAllocations(), initial_allocs, "zero leaks: Result objects");

    // 9. A struct-typed field holds its own copy, freed with its holder
    asserteq(nestedStructs(), 50 + 4 + 60 + 7 + 3 + 9, "nested struct fields are copies");
    asserteq(activeAllocations(), initial_allocs, "zero leaks: nested struct fields");

    // 10. Containers and Option own plain structs by value; raw memory deep-copies owning fields
    asserteq(containerStructs(), 12, "container elements are copies");
    asserteq(activeAllocations(), initial_allocs, "zero leaks: plain structs in containers");
    asserteq(rawOwning(), 1 + 1 + 5, "raw memory holds deep copies");
    asserteq(activeAllocations(), initial_allocs, "zero leaks: owning fields in raw memory");

    // 6. A returned element view stays valid (its collection is not destroyed under it)
    let kept = returnedView();
    asserteq(get<int>(kept, 0), 41, "returned view is still valid");

    // 8. Interpolation temporaries are freed: only the final string remains
    asserteq(interpolated(7), 1, "interpolation keeps one allocation");
    return 0;
}
"#;
    let g9_reg_file = out_dir.join(format!("g9_regression_{}.sal", std::process::id()));
    let mut g9_used_gen2 = false;
    let g9_passed = if fs::write(&g9_reg_file, g9_drop_source).is_ok() {
        let exe_name = if cfg!(windows) {
            format!("g9_regression_{}.exe", std::process::id())
        } else {
            format!("g9_regression_{}", std::process::id())
        };
        let target_exe = out_dir.join(&exe_name);
        let _ = fs::remove_file(&target_exe);
        let (build_ok, used_gen2) = compile_with_gen2(&g9_reg_file, &target_exe);
        g9_used_gen2 = used_gen2;
        let exec_ok = build_ok
            && execute_binary(&target_exe)
                .map(|(ok, _)| ok)
                .unwrap_or(false);
        let _ = fs::remove_file(&g9_reg_file);
        let _ = fs::remove_file(&target_exe);
        exec_ok
    } else {
        false
    };

    gates.push(GateResult {
        id: "G9".to_string(),
        name: "Ownership/drop regression passes".to_string(),
        passed: g9_passed,
        details: if g9_passed && g9_used_gen2 {
            "Instrumented heap tracking verified via C2 self-hosted native compiler: zero-leak RAII drop cleanup across compiler symbol tables & nested collections".to_string()
        } else {
            "Not certified: the C2 self-hosted compiler is missing, failed to compile the ownership regression, or the compiled test failed (host-compiler results are not accepted)".to_string()
        },
    });

    // -------------------------------------------------------------------------
    // Gate G10: ABI is frozen and verified
    // -------------------------------------------------------------------------
    // One manifest pair for every gate (G10 ABI, G14 bundle, G15 freeze, G16 docs); tests point it at copies
    let manifest_json_path = std::env::var("SALIVO_MANIFEST_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|_| repo_root.join("STAGE_3_MANIFEST.json"));
    let manifest_toml_path = manifest_json_path.with_extension("toml");

    // Frozen ABI layouts: (TOML key, JSON key, Salivo probe type). JSON and TOML must agree, and the
    // C2-compiled probe must report exactly the manifest's sizes.
    let abi_types: [(&str, &str, &str); 8] = [
        ("String", "String", "String"),
        ("StrSlice", "StrSlice", "StrSlice"),
        ("Vec", "Vec<T>", "Vec<int>"),
        ("HashMap", "HashMap<K, V>", "HashMap<int, int>"),
        ("HashSet", "HashSet<T>", "HashSet<int>"),
        ("Deque", "Deque<T>", "Deque<int>"),
        ("Option", "Option<T>", "Option<int>"),
        ("Result", "Result<T, E>", "Result<int, int>"),
    ];
    let manifest_json: Option<serde_json::Value> = fs::read_to_string(&manifest_json_path)
        .ok()
        .and_then(|c| serde_json::from_str(&c).ok());
    let manifest_toml: Option<toml::Value> = fs::read_to_string(&manifest_toml_path)
        .ok()
        .and_then(|c| toml::from_str(&c).ok());
    let manifest_layouts: Option<Vec<(u64, u64)>> = match (&manifest_json, &manifest_toml) {
        (Some(j), Some(t)) => abi_types
            .iter()
            .map(|(toml_key, json_key, _)| {
                let field = |name: &str| {
                    let from_json = j["frozen_abi"]["structures"][*json_key][name].as_u64();
                    let from_toml = t
                        .get("abi")
                        .and_then(|a| a.get("structures"))
                        .and_then(|st| st.get(*toml_key))
                        .and_then(|e| e.get(name))
                        .and_then(|v| v.as_integer())
                        .map(|v| v as u64);
                    match (from_json, from_toml) {
                        (Some(a), Some(b)) if a == b && a > 0 => Some(a),
                        _ => None,
                    }
                };
                Some((field("size_bytes")?, field("align_bytes")?))
            })
            .collect(),
        _ => None,
    };

    let mut g10_used_gen2 = false;
    let compiler_layout_ok = if let Some(ref sizes) = manifest_layouts {
        let mut g10_probe_source = String::from(
            "module g10_abi_probe;\n><salivo.std.mem::{size_of, align_of};\n><salivo.std.strings::{String, StrSlice};\n><salivo.std.collections::{Vec, HashMap, HashSet, Deque};\n><salivo.std.core::{Option, Result};\n\nstruct G10Big {\n    int a;\n    int b;\n    bool c;\n}\n\nstruct G10Nest {\n    int a;\n    Vec<int> v;\n}\n\npub func main() -> int {\n    // User structs: size must come from the semantic layout, not a table\n    if (size_of<G10Big>() != 24) { return 2; }\n    if (size_of<G10Nest>() != 32) { return 3; }\n",
        );
        for (i, ((_, _, probe_ty), (size, align))) in abi_types.iter().zip(sizes.iter()).enumerate()
        {
            g10_probe_source.push_str(&format!(
                "    if (size_of<{0}>() != {1}) {{ return {3}; }}\n    if (align_of<{0}>() != {2}) {{ return {4}; }}\n",
                probe_ty,
                size,
                align,
                i + 10,
                i + 30
            ));
        }
        g10_probe_source.push_str("    return 0;\n}\n");
        let g10_probe_file = out_dir.join(format!("g10_probe_{}.sal", std::process::id()));
        let target_exe = out_dir.join(if cfg!(windows) {
            format!("g10_probe_{}.exe", std::process::id())
        } else {
            format!("g10_probe_{}", std::process::id())
        });
        let _ = fs::remove_file(&target_exe);
        let ok = if fs::write(&g10_probe_file, &g10_probe_source).is_ok() {
            let (build_ok, used_gen2) = compile_with_gen2(&g10_probe_file, &target_exe);
            g10_used_gen2 = used_gen2;
            build_ok
                && execute_binary(&target_exe)
                    .map(|(ok, _)| ok)
                    .unwrap_or(false)
        } else {
            false
        };
        let _ = fs::remove_file(&g10_probe_file);
        let _ = fs::remove_file(&target_exe);
        ok
    } else {
        false
    };

    let g10_passed = compiler_layout_ok && g10_used_gen2;

    gates.push(GateResult {
        id: "G10".to_string(),
        name: "ABI is frozen and verified".to_string(),
        passed: g10_passed,
        details: if g10_passed {
            "JSON and TOML frozen layouts agree, and a C2-compiled size_of probe generated from them matches for String, StrSlice, Vec, HashMap, HashSet, Deque, Option, Result".to_string()
        } else if manifest_layouts.is_none() {
            "Not certified: frozen ABI layouts are missing, non-positive, or differ between STAGE_3_MANIFEST.json and STAGE_3_MANIFEST.toml".to_string()
        } else {
            "Not certified: the C2 self-hosted compiler failed to build the ABI probe, or its size_of results differ from the frozen manifest layouts".to_string()
        },
    });

    // -------------------------------------------------------------------------
    // Gate G11: Runtime/stdlib compatibility verified
    // -------------------------------------------------------------------------
    let runtime_c = repo_root
        .join("crates")
        .join("salivo_backend")
        .join("src")
        .join("salivo_task_runtime.c");
    // The Stage 3 runtime is emitted into every executable, so it is verified by running a
    // C2-compiled program that exercises the allocator, allocation tracking, and file APIs.
    let g11_tmp = out_dir.join(format!("g11_runtime_probe_{}.tmp", std::process::id()));
    let g11_tmp_text = clean_path(&g11_tmp).to_string_lossy().replace('\\', "/");
    let g11_probe_source = format!(
        r#"module g11_runtime_probe;
><salivo.std.collections::{{Vec, vecNew, push}};
><salivo.std.io::{{readStr, writeStr}};
><salivo.std.fs::{{pathExists, removeFile}};
><salivo.std.mem::{{activeAllocations}};

pub func allocationDelta() -> int {{
    let before = activeAllocations();
    let mut v = vecNew<int>();
    v = push<int>(v, 7);
    return activeAllocations() - before;
}}

pub func scaled(int n, float step) -> float {{
    return n * step;
}}

pub func accumulate() -> float {{
    let mut acc = 0.0;
    let mut i = 0;
    while (i < 3) {{
        acc = acc + 0.25;
        i = i + 1;
    }}
    return acc;
}}

pub func main() -> int {{
    let baseline = activeAllocations();
    if (scaled(3, 0.5) != 1.5) {{ return 9; }}
    if (accumulate() != 0.75) {{ return 10; }}
    if (2 + 3 * 4 != 14 || (0 - 7) / 2 != 0 - 3 || (0 - 7) % 2 != 0 - 1) {{ return 12; }}
    if (allocationDelta() <= 0) {{ return 2; }}
    if (activeAllocations() != baseline) {{ return 3; }}
    if (intstr(42) != "42") {{ return 11; }}
    let path = "{path}";
    let written = writeStr(path, "stage3-runtime");
    if (!written.is_ok) {{ return 4; }}
    if (!pathExists(path)) {{ return 5; }}
    let content = readStr(path);
    if (!content.is_ok) {{ return 6; }}
    if (content.value != "stage3-runtime") {{ return 7; }}
    removeFile(path);
    if (pathExists(path)) {{ return 8; }}
    return 0;
}}
"#,
        path = g11_tmp_text
    );
    let g11_probe_file = out_dir.join(format!("g11_runtime_probe_{}.sal", std::process::id()));
    let g11_probe_exe = out_dir.join(if cfg!(windows) {
        format!("g11_runtime_probe_{}.exe", std::process::id())
    } else {
        format!("g11_runtime_probe_{}", std::process::id())
    });
    let _ = fs::remove_file(&g11_probe_exe);
    let _ = fs::remove_file(&g11_tmp);
    let mut g11_used_gen2 = false;
    let g11_passed = if fs::write(&g11_probe_file, &g11_probe_source).is_ok() {
        let (build_ok, used_gen2) = compile_with_gen2(&g11_probe_file, &g11_probe_exe);
        g11_used_gen2 = used_gen2;
        let ran = build_ok
            && execute_binary(&g11_probe_exe)
                .map(|(ok, _)| ok)
                .unwrap_or(false);
        let _ = fs::remove_file(&g11_probe_file);
        let _ = fs::remove_file(&g11_probe_exe);
        ran && used_gen2 && !g11_tmp.exists()
    } else {
        false
    };
    let _ = fs::remove_file(&g11_tmp);

    gates.push(GateResult {
        id: "G11".to_string(),
        name: "Runtime/stdlib compatibility verified".to_string(),
        passed: g11_passed,
        details: if g11_passed && g11_used_gen2 {
            "C2-compiled runtime probe passed: salivo_alloc/salivo_deallocate with activeAllocations balance, writeStr, readStr round-trip, pathExists, removeFile".to_string()
        } else {
            "Not certified: the C2 self-hosted compiler failed to build the runtime probe, or the probe failed an allocator or file API check".to_string()
        },
    });

    // -------------------------------------------------------------------------
    // Gate G12: Host dependencies are declared and audited
    // -------------------------------------------------------------------------
    // Derived from the C2 build itself: the external C symbols its IR declares and the link command
    // it runs must match the stage3_host_boundary declared (identically) in both manifests.
    let stage3_dir = repo_root.join("compiler").join("stage3");
    let mut undeclared_imports: Vec<String> = Vec::new();
    for source_name in &list_stage3_sources(&stage3_dir) {
        let path = stage3_dir.join(source_name);
        if let Ok(content) = fs::read_to_string(&path) {
            for line in content.lines() {
                let trimmed = line.trim();
                if let Some(target) = trimmed.strip_prefix("><") {
                    if !(target.starts_with("salivo.std.")
                        || target.starts_with("compiler.stage3."))
                    {
                        undeclared_imports.push(format!("{}:{}", source_name, target));
                    }
                }
            }
        }
    }

    let declared_boundary = |key: &str| -> Option<Vec<String>> {
        let from_json: Option<Vec<String>> = manifest_json.as_ref().and_then(|j| {
            j["stage3_host_boundary"][key].as_array().map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
        });
        let from_toml: Option<Vec<String>> = manifest_toml.as_ref().and_then(|t| {
            t.get("stage3_host_boundary")
                .and_then(|b| b.get(key))
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect()
                })
        });
        match (from_json, from_toml) {
            (Some(mut a), Some(mut b)) => {
                a.sort();
                b.sort();
                if a == b {
                    Some(a)
                } else {
                    None
                }
            }
            _ => None,
        }
    };
    // Portable symbols plus the ones this platform spells differently (e.g. `_access` on Windows,
    // `access` elsewhere). Only the current platform's entry is required, so the audit stays exact
    // on each platform instead of accepting both spellings everywhere.
    let platform_key = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    };
    let platform_symbols: Option<Vec<String>> = {
        let from_json: Option<Vec<String>> = manifest_json.as_ref().and_then(|j| {
            j["stage3_host_boundary"]["platform_symbols"][platform_key]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect()
                })
        });
        let from_toml: Option<Vec<String>> = manifest_toml.as_ref().and_then(|t| {
            t.get("stage3_host_boundary")
                .and_then(|b| b.get("platform_symbols"))
                .and_then(|p| p.get(platform_key))
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect()
                })
        });
        match (from_json, from_toml) {
            (Some(mut a), Some(mut b)) => {
                a.sort();
                b.sort();
                if a == b {
                    Some(a)
                } else {
                    None
                }
            }
            (None, None) => Some(Vec::new()),
            _ => None,
        }
    };
    let declared_symbols = match (declared_boundary("external_symbols"), platform_symbols) {
        (Some(mut portable), Some(platform)) => {
            portable.extend(platform);
            portable.sort();
            portable.dedup();
            Some(portable)
        }
        _ => None,
    };
    let declared_libs = declared_boundary("link_libraries");
    let declared_tools = declared_boundary("toolchain");

    let gen2_ir =
        fs::read_to_string(out_dir.join(format!("{}.ll", gen2_bin_name))).unwrap_or_default();
    let mut ir_symbols: Vec<String> = gen2_ir
        .lines()
        .filter(|l| l.starts_with("declare "))
        .filter_map(|l| l.split('@').nth(1))
        .map(|rest| {
            rest.split('(')
                .next()
                .unwrap_or("")
                .trim_matches('"')
                .to_string()
        })
        .filter(|name| !name.is_empty() && !name.starts_with("llvm."))
        .collect();
    ir_symbols.sort();
    ir_symbols.dedup();

    let mut link_tools: Vec<String> = Vec::new();
    let mut link_libs: Vec<String> = Vec::new();
    // The link command is assembled from string constants: the one starting with `clang ` names the
    // driver, and every `-l<lib>` in any constant is a linked library
    for line in gen2_ir.lines().filter(|l| l.starts_with("@.str")) {
        if let Some(start) = line.find("c\"") {
            let body = &line[start + 2..];
            let body = body.split("\\00").next().unwrap_or("");
            if body.starts_with("clang ") {
                link_tools.push("clang".to_string());
            }
            for tok in body.split_whitespace() {
                if let Some(lib) = tok.strip_prefix("-l") {
                    if !lib.is_empty() && lib.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    {
                        link_libs.push(lib.to_string());
                    }
                }
            }
        }
    }
    link_tools.sort();
    link_tools.dedup();
    link_libs.sort();
    link_libs.dedup();

    let symbols_match = declared_symbols
        .as_ref()
        .map(|d| *d == ir_symbols)
        .unwrap_or(false);
    let tools_ok = !link_tools.is_empty()
        && declared_tools
            .as_ref()
            .map(|d| link_tools.iter().all(|t| d.contains(t)))
            .unwrap_or(false);
    let libs_ok = declared_libs
        .as_ref()
        .map(|d| link_libs.iter().all(|l| d.contains(l)))
        .unwrap_or(false);
    let g12_passed = !gen2_ir.is_empty()
        && undeclared_imports.is_empty()
        && symbols_match
        && tools_ok
        && libs_ok;

    let g12_details = if g12_passed {
        format!(
            "C2 IR declares exactly the {} manifest-declared external C symbols; link driver ({}) and libraries ({}) are declared; imports bounded to salivo.std.* and compiler.stage3.*",
            ir_symbols.len(),
            link_tools.join(", "),
            link_libs.join(", ")
        )
    } else if gen2_ir.is_empty() {
        "Not certified: the C2 LLVM IR is missing, so host dependencies cannot be derived"
            .to_string()
    } else if !undeclared_imports.is_empty() {
        format!("Undeclared imports: {}", undeclared_imports.join(", "))
    } else if !symbols_match {
        let declared = declared_symbols.unwrap_or_default();
        let undeclared: Vec<&String> = ir_symbols
            .iter()
            .filter(|s| !declared.contains(s))
            .collect();
        let unused: Vec<&String> = declared
            .iter()
            .filter(|s| !ir_symbols.contains(s))
            .collect();
        format!(
            "External C symbols differ from stage3_host_boundary (or JSON and TOML disagree): undeclared {:?}, declared but unused {:?}",
            undeclared, unused
        )
    } else {
        format!(
            "Link command uses undeclared tools or libraries (or JSON and TOML disagree): tools {:?}, libraries {:?}",
            link_tools, link_libs
        )
    };

    gates.push(GateResult {
        id: "G12".to_string(),
        name: "Host dependencies are declared".to_string(),
        passed: g12_passed,
        details: g12_details,
    });

    // -------------------------------------------------------------------------
    // Gate G13: Clean bootstrap succeeds
    // -------------------------------------------------------------------------
    let clean_test_dir = out_dir.join("clean_verification_test");
    if clean_test_dir.exists() {
        let _ = fs::remove_dir_all(&clean_test_dir);
    }
    // Clear ThinLTO cache so stale modules cannot influence the clean rebuild
    let ltocache_dir = repo_root.join("target").join("ltocache");
    if ltocache_dir.exists() {
        let _ = fs::remove_dir_all(&ltocache_dir);
    }
    // Full clean chain from scratch: C0 -> C1 -> C2 -> C3 in an empty directory, no C0 build output reused.
    // Passes only when clean C2 == clean C3 == the C2 of the main chain (reproducible from a clean state).
    let exe = |name: &str| {
        if cfg!(windows) {
            format!("{}.exe", name)
        } else {
            name.to_string()
        }
    };
    let g13_result: Result<String, String> = (|| {
        fs::create_dir_all(&clean_test_dir)
            .map_err(|e| format!("cannot create {}: {}", clean_test_dir.display(), e))?;
        if fs::read_dir(&clean_test_dir)
            .map(|mut d| d.next().is_some())
            .unwrap_or(true)
        {
            return Err("clean directory is not empty".to_string());
        }
        // C0 -> C1 as in the main chain: the seed through LLVM, else the Rust pipeline
        let clean_c1 = clean_test_dir.join(exe("salivoc_clean_gen1"));
        let clean_c2 = clean_test_dir.join(exe("salivoc_clean_gen2"));
        let clean_c3 = clean_test_dir.join(exe("salivoc_clean_gen3"));
        let mut steps: Vec<(PathBuf, PathBuf, bool)> = Vec::new();
        match (&seed, gen1_rust) {
            (Some((_, copy)), false) => steps.push((copy.clone(), clean_c1.clone(), true)),
            _ => {
                if built_output_default.exists() {
                    fs::remove_file(&built_output_default)
                        .map_err(|e| format!("cannot remove stale C0 output: {}", e))?;
                }
                commands::build(
                    &stage3_src_dir.to_string_lossy(),
                    false,
                    false,
                    salivo_backend::target::SalivoOptLevel::Aggressive,
                    true,
                    crate::stage3_driver::CompilerChoice::Rust,
                )
                .map_err(|e| format!("C0 failed to rebuild C1: {:?}", e))?;
                fs::copy(&built_output_default, &clean_c1)
                    .map_err(|e| format!("C0 produced no C1: {}", e))?;
            }
        }
        let mut c1x = clean_c1.clone();
        if c1_compiler != gen1_path {
            let clean_c1b = clean_test_dir.join(exe("salivoc_clean_gen1b"));
            steps.push((clean_c1.clone(), clean_c1b.clone(), true));
            c1x = clean_c1b;
        }
        steps.push((c1x, clean_c2.clone(), false));
        steps.push((clean_c2.clone(), clean_c3.clone(), false));
        for (compiler, output, llvm_only) in &steps {
            let o = stage3_self_build(
                compiler,
                output,
                &repo_root,
                &stage3_src_dir,
                target_os,
                target_triple,
                *llvm_only,
            )
            .map_err(|e| format!("{} failed to start: {}", compiler.display(), e))?;
            if !o.status.success() || !output.exists() {
                return Err(format!(
                    "{} failed to build {}: exit={:?}, stdout={}, stderr={}",
                    compiler.display(),
                    output.display(),
                    o.status.code(),
                    String::from_utf8_lossy(&o.stdout).trim(),
                    String::from_utf8_lossy(&o.stderr).trim()
                ));
            }
        }
        let c2 = compute_sha256(&clean_c2).map_err(|e| e.to_string())?;
        let c3 = compute_sha256(&clean_c3).map_err(|e| e.to_string())?;
        if c2 != c3 {
            return Err(format!(
                "clean chain did not converge: C2 {} != C3 {}",
                c2, c3
            ));
        }
        if c2 != gen2_sha {
            return Err(format!(
                "clean chain C2 {} differs from main chain C2 {}",
                c2, gen2_sha
            ));
        }
        Ok(format!(
            "Clean C0 -> C1 -> C2 -> C3 rebuild converged to the main chain: C2 = C3 = {}",
            c2
        ))
    })();
    let _ = fs::remove_dir_all(&clean_test_dir);
    let g13_passed = g13_result.is_ok();
    let g13_details = match g13_result {
        Ok(d) => d,
        Err(e) => format!("Clean bootstrap failed: {}", e),
    };

    gates.push(GateResult {
        id: "G13".to_string(),
        name: "Clean bootstrap succeeds".to_string(),
        passed: g13_passed,
        details: g13_details,
    });

    // -------------------------------------------------------------------------
    // Gate G14: Release artifact succeeds
    // -------------------------------------------------------------------------
    // G14 packs a CANDIDATE bundle; once G15 freezes the manifest the bundle is rebuilt as FROZEN
    let release_timestamp = format_utc_timestamp(resolve_freeze_epoch(
        caller_source_date_epoch.as_deref(),
        &repo_root,
    ));
    let release_artifact_path = out_dir.join("salivo_stage3_bootstrap_manifest.json");
    let bundle_path = out_dir.join("salivo_stage3_release_bundle.tar.gz");
    let gen2_member = if cfg!(windows) {
        "bin/salivoc_gen2.exe"
    } else {
        "bin/salivoc_gen2"
    };
    let gen3_member = if cfg!(windows) {
        "bin/salivoc_gen3.exe"
    } else {
        "bin/salivoc_gen3"
    };
    // Packs the bundle (any write error fails), then re-opens it and checks every member against its source:
    // C2/C3 bytes hash to this run's C2/C3 SHA, manifests and runtime are byte-identical to the files used.
    let write_release = |status: &str| -> Result<(), String> {
        let release_manifest = serde_json::json!({
            "schema_version": "1.0.0",
            "stage": "Stage 35.4",
            "status": status,
            "target_triple": host_target_triple(),
            "timestamp_utc": release_timestamp,
            "bootstrap_chain": ["C0", "C1", "C2", "C3"],
            "convergence": {
                "converged": converged,
                "bit_for_bit_identical": bit_for_bit,
                "c2_sha256": gen2_sha,
                "c3_sha256": gen3_sha
            },
            "artifacts": [
                { "name": "salivoc_gen1", "path": gen1_path.to_string_lossy(), "size": gen1_size, "sha256": gen1_sha },
                { "name": "salivoc_gen2", "path": gen2_path.to_string_lossy(), "size": gen2_size, "sha256": gen2_sha },
                { "name": "salivoc_gen3", "path": gen3_path.to_string_lossy(), "size": gen3_size, "sha256": gen3_sha }
            ]
        });
        let io = |what: &str, e: std::io::Error| format!("{}: {}", what, e);
        fs::write(
            &release_artifact_path,
            serde_json::to_string_pretty(&release_manifest).map_err(|e| e.to_string())?,
        )
        .map_err(|e| io("write release manifest", e))?;
        let files: [(&Path, &str); 6] = [
            (&gen2_path, gen2_member),
            (&gen3_path, gen3_member),
            (
                &release_artifact_path,
                "salivo_stage3_bootstrap_manifest.json",
            ),
            (&manifest_json_path, "STAGE_3_MANIFEST.json"),
            (&manifest_toml_path, "STAGE_3_MANIFEST.toml"),
            (&runtime_c, "runtime/salivo_task_runtime.c"),
        ];
        let bf = fs::File::create(&bundle_path).map_err(|e| io("create bundle", e))?;
        let mut tar = Builder::new(GzEncoder::new(bf, Compression::default()));
        for (src, member) in &files {
            tar.append_path_with_name(src, member)
                .map_err(|e| io(&format!("pack {}", member), e))?;
        }
        tar.append_dir_all("std", repo_root.join("std"))
            .map_err(|e| io("pack std", e))?;
        tar.into_inner()
            .and_then(|gz| gz.finish())
            .map_err(|e| io("finish bundle", e))?;

        let f = fs::File::open(&bundle_path).map_err(|e| io("re-open bundle", e))?;
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(f));
        let mut members: std::collections::HashMap<String, Vec<u8>> =
            std::collections::HashMap::new();
        let mut has_std = false;
        for entry in archive.entries().map_err(|e| io("read bundle", e))? {
            let mut entry = entry.map_err(|e| io("read bundle entry", e))?;
            let name = entry
                .path()
                .map_err(|e| io("read member name", e))?
                .to_string_lossy()
                .replace('\\', "/");
            if name.starts_with("std/") && name.ends_with(".sal") {
                has_std = true;
            } else if files.iter().any(|(_, m)| *m == name) {
                let mut bytes = Vec::new();
                std::io::Read::read_to_end(&mut entry, &mut bytes)
                    .map_err(|e| io(&format!("read {}", name), e))?;
                members.insert(name, bytes);
            }
        }
        if !has_std {
            return Err("bundle has no std/*.sal sources".to_string());
        }
        for (src, member) in &files {
            let packed = members
                .get(*member)
                .ok_or_else(|| format!("bundle is missing {}", member))?;
            let expected_sha = if *member == gen2_member {
                Some(&gen2_sha)
            } else if *member == gen3_member {
                Some(&gen3_sha)
            } else {
                None
            };
            match expected_sha {
                Some(sha) => {
                    let mut hasher = Sha256::new();
                    hasher.update(packed);
                    let got = hasher.finalize().to_uppercase();
                    if sha.is_empty() || got != *sha {
                        return Err(format!("bundle {} SHA {} != run SHA {}", member, got, sha));
                    }
                }
                None => {
                    let on_disk =
                        fs::read(src).map_err(|e| io(&format!("read {}", src.display()), e))?;
                    if *packed != on_disk {
                        return Err(format!("bundle {} differs from {}", member, src.display()));
                    }
                }
            }
        }
        Ok(())
    };
    let g14_result = write_release(if converged { "CANDIDATE" } else { "UNVERIFIED" });
    let g14_passed = g14_result.is_ok();

    gates.push(GateResult {
        id: "G14".to_string(),
        name: "Release artifact succeeds".to_string(),
        passed: g14_passed,
        details: match &g14_result {
            Ok(()) => format!(
                "Published {} and re-verified it: C2/C3 members hash to this run's SHA {}, manifests, runtime and std match their sources",
                bundle_path.display(),
                gen2_sha
            ),
            Err(e) => format!("Release bundle failed: {}", e),
        },
    });

    // -------------------------------------------------------------------------
    // Gate G16: Documentation matches source (evaluated before G15, which depends on it)
    // -------------------------------------------------------------------------
    let manifest_path = manifest_json_path.clone();
    let manifest_value: Option<serde_json::Value> = fs::read_to_string(&manifest_path)
        .ok()
        .and_then(|c| serde_json::from_str(&c).ok());
    let g1_to_g14_passed = gates.iter().all(|g| g.passed);
    let main_sal_text = fs::read_to_string(stage3_src_dir.join("main.sal")).unwrap_or_default();
    let docs = collect_documentation(&repo_root);
    let g16_issues = verify_documentation_matches_source(
        &list_stage3_sources(&stage3_src_dir),
        &bootstrap_source_list(&main_sal_text),
        manifest_value.as_ref(),
        &docs,
        g1_to_g14_passed,
        &gen2_sha,
    );
    let g16_passed = g16_issues.is_empty();

    // -------------------------------------------------------------------------
    // Gate G15: Freeze manifest validates against this bootstrap run
    // -------------------------------------------------------------------------
    let evidence = FreezeEvidence {
        c2_sha256: gen2_sha.clone(),
        c3_sha256: gen3_sha.clone(),
        source_fingerprint: stage3_source_fingerprint(&stage3_src_dir),
        runtime_fingerprint: compute_sha256(&runtime_c).unwrap_or_default(),
    };
    let freeze_prerequisites = g1_to_g14_passed && g16_passed;
    let manifest_toml_path = manifest_path.with_extension("toml");
    let mut g15_details = String::new();
    // Freezing is idempotent: a manifest already bound to this exact run keeps its original freeze time
    let already_frozen = fs::read_to_string(&manifest_path)
        .ok()
        .and_then(|c| serde_json::from_str::<serde_json::Value>(&c).ok())
        .map(|m| {
            let toml_text = fs::read_to_string(&manifest_toml_path).ok();
            validate_freeze_manifest(&m, toml_text.as_deref(), &evidence, freeze_prerequisites)
                .is_ok()
        })
        .unwrap_or(false);
    if options.freeze && already_frozen {
        g15_details
            .push_str("Freeze evidence already recorded for this run; manifest left unchanged. ");
    } else if options.freeze && freeze_prerequisites && manifest_path.exists() {
        let freeze_timestamp = format_utc_timestamp(resolve_freeze_epoch(
            caller_source_date_epoch.as_deref(),
            &repo_root,
        ));
        match write_freeze_evidence(
            &manifest_path,
            &manifest_toml_path,
            &evidence,
            &freeze_timestamp,
        ) {
            Ok(()) => g15_details.push_str("Freeze evidence recorded in manifest. "),
            Err(e) => g15_details.push_str(&format!("Failed to record freeze evidence: {}. ", e)),
        }
    }
    let g15_result = match fs::read_to_string(&manifest_path)
        .ok()
        .and_then(|c| serde_json::from_str::<serde_json::Value>(&c).ok())
    {
        Some(manifest) => {
            let toml_text = fs::read_to_string(&manifest_toml_path).ok();
            validate_freeze_manifest(
                &manifest,
                toml_text.as_deref(),
                &evidence,
                freeze_prerequisites,
            )
        }
        None => Err(format!(
            "manifest {} is missing or not valid JSON",
            manifest_path.display()
        )),
    };
    let g15_passed = g15_result.is_ok();
    // The frozen manifest, C2/C3 and runtime are republished together and re-verified as one evidence set
    let g15_bundle = if g15_passed {
        write_release("FROZEN")
    } else {
        Ok(())
    };
    if let Err(e) = &g15_bundle {
        g15_details.push_str(&format!("Frozen release bundle failed: {}. ", e));
    }
    let mut g15_passed = g15_passed && g15_bundle.is_ok();
    // --freeze publishes the verified evidence set beside the manifest it froze (the repository's
    // `release/` for the canonical manifest), so the C2/C3 binaries travel with the source snapshot
    if options.freeze && g15_passed {
        let publish = (|| -> Result<PathBuf, String> {
            let dir = manifest_path.parent().unwrap_or(&repo_root).join("release");
            fs::create_dir_all(&dir).map_err(|e| format!("create {}: {}", dir.display(), e))?;
            let published = dir.join("salivo_stage3_release_bundle.tar.gz");
            fs::copy(&bundle_path, &published).map_err(|e| format!("publish bundle: {}", e))?;
            if fs::read(&published).ok() != fs::read(&bundle_path).ok() {
                return Err("published bundle differs from the verified bundle".to_string());
            }
            let sha = compute_sha256(&published).map_err(|e| e.to_string())?;
            fs::write(
                dir.join("salivo_stage3_release_bundle.tar.gz.sha256"),
                format!("{}  salivo_stage3_release_bundle.tar.gz\n", sha),
            )
            .map_err(|e| format!("write bundle checksum: {}", e))?;
            Ok(published)
        })();
        match publish {
            Ok(p) => g15_details.push_str(&format!(
                "Published frozen evidence bundle {}. ",
                p.display()
            )),
            Err(e) => {
                g15_details.push_str(&format!("Publishing the frozen bundle failed: {}. ", e));
                g15_passed = false;
            }
        }
    }
    match g15_result {
        Ok(()) => g15_details.push_str(&format!(
            "Manifest {} is FROZEN and bound to this run (C2 = C3 = {}, sources {}, runtime {})",
            manifest_path.display(),
            evidence.c2_sha256,
            evidence.source_fingerprint,
            evidence.runtime_fingerprint
        )),
        Err(reason) => g15_details.push_str(&format!("Not frozen: {}", reason)),
    }

    gates.push(GateResult {
        id: "G15".to_string(),
        name: "Freeze manifest validates".to_string(),
        passed: g15_passed,
        details: g15_details,
    });

    gates.push(GateResult {
        id: "G16".to_string(),
        name: "Documentation matches source".to_string(),
        passed: g16_passed,
        details: if g16_passed {
            format!(
                "Bootstrap source list and manifest inventory match the Stage 3 source tree; all {} repository documents (root *.md, docs/**) make no unverified freeze claim and quote no C2/C3 hash other than {}",
                docs.len(),
                gen2_sha
            )
        } else {
            g16_issues.join("; ")
        },
    });

    let total_gates = gates.len();
    let passed_gates = gates.iter().filter(|g| g.passed).count();
    let all_passed = passed_gates == total_gates;

    let report = Stage3FreezeReport {
        stage: "Stage 35.4 — Self-Hosting Bootstrap Stage 3 Freeze".to_string(),
        compiler_version: "0.1.0".to_string(),
        language_version: "1.0.0-stage3".to_string(),
        stdlib_version: "1.0.0-stage3".to_string(),
        runtime_abi_version: "1.0.0".to_string(),
        target_triple: host_target_triple().to_string(),
        timestamp_utc: release_timestamp.clone(),
        bootstrap_converged: converged,
        bit_for_bit_identical: bit_for_bit,
        generations,
        gates: gates.clone(),
        all_gates_passed: all_passed,
        total_gates,
        passed_gates,
    };

    let report_json = serde_json::to_string_pretty(&report)
        .map_err(|e| CompilerError::BackendError(format!("JSON serialization error: {}", e)))?;

    let report_file = out_dir.join("STAGE_3_FREEZE_REPORT.json");
    fs::write(&report_file, &report_json).map_err(CompilerError::IoError)?;

    if options.json {
        println!("{}", report_json);
    } else {
        println!("===============================================================================");
        println!("       SALIVO STAGE 35.4 — SELF-HOSTING BOOTSTRAP STAGE 3 FREEZE REPORT        ");
        println!("===============================================================================");
        println!("Target Triple         : {}", report.target_triple);
        println!("Compiler Version      : {}", report.compiler_version);
        println!(
            "Language / Stdlib ABI : {} / {}",
            report.language_version, report.stdlib_version
        );
        println!(
            "Bootstrap Convergence : {} (Bit-for-Bit Identical: {})",
            if report.bootstrap_converged {
                "YES"
            } else {
                "NO"
            },
            report.bit_for_bit_identical
        );
        println!(
            "Total Gates Evaluated : {}",
            format_gate_summary(report.passed_gates, report.total_gates)
        );
        println!("-------------------------------------------------------------------------------");
        println!("GATES BREAKDOWN:");
        for g in &report.gates {
            let status = if g.passed { "🟢 PASS" } else { "🔴 FAIL" };
            println!("  [{}] {:<38} : {} | {}", g.id, g.name, status, g.details);
        }
        println!("-------------------------------------------------------------------------------");
        println!("GENERATIONS SUMMARY:");
        for gen in &report.generations {
            println!(
                "  Gen {}: {:<16} Size: {:<8} bytes | SHA: {}",
                gen.generation, gen.name, gen.size_bytes, gen.sha256
            );
        }
        println!("===============================================================================");
        println!(
            "{}",
            format_final_verdict(
                report.all_gates_passed,
                report.passed_gates,
                report.total_gates
            )
        );
        println!("Elapsed Time : {:.2?}", start_time.elapsed());
        println!("===============================================================================");
    }

    if !all_passed {
        return Err(CompilerError::SemanticError(vec![
            "Stage 35.4 Bootstrap Freeze Gate Failure: Not all mandatory gates passed".to_string(),
        ]));
    }

    Ok(())
}

#[cfg(test)]
mod freeze_certification_tests {
    use super::*;

    fn evidence() -> FreezeEvidence {
        FreezeEvidence {
            c2_sha256: "AAA".to_string(),
            c3_sha256: "AAA".to_string(),
            source_fingerprint: "SRC".to_string(),
            runtime_fingerprint: "RT".to_string(),
        }
    }

    fn frozen_manifest() -> serde_json::Value {
        let triple = host_target_triple();
        serde_json::json!({
            "stage": "35.4",
            "status": "FROZEN",
            "freeze_timestamp_utc": "2026-09-17T00:00:00Z",
            "metadata": { "compiler_version": "0.1.0" },
            "freeze_evidence": {
                triple: {
                    "c2_sha256": "AAA", "c3_sha256": "AAA",
                    "source_fingerprint": "SRC", "runtime_fingerprint": "RT"
                }
            }
        })
    }

    #[test]
    fn verdict_is_red_unless_every_gate_passed() {
        assert!(format_final_verdict(true, 16, 16).contains("🟢"));
        let red = format_final_verdict(false, 12, 16);
        assert!(red.contains("🔴") && red.contains("4 of 16") && !red.contains("FROZEN\n"));
        assert!(!format_final_verdict(false, 12, 16).contains("VERIFIED COMPLETE"));
        assert_eq!(format_gate_summary(12, 16), "12/16 Passed (75%)");
    }

    fn frozen_toml() -> String {
        rewrite_toml_freeze(
            "[manifest]\nstatus = \"PENDING_VERIFICATION\"\nfreeze_timestamp_utc = \"\"\n",
            &evidence(),
            "2026-09-17T00:00:00Z",
            host_target_triple(),
        )
    }

    #[test]
    fn hand_edited_frozen_manifest_is_rejected() {
        let frozen = frozen_toml();
        let toml = frozen.as_str();
        let bare = serde_json::json!({ "stage": "35.4", "status": "FROZEN", "metadata": { "compiler_version": "0.1.0" } });
        assert!(validate_freeze_manifest(&bare, Some(toml), &evidence(), true).is_err());
        assert!(
            validate_freeze_manifest(&frozen_manifest(), Some(toml), &evidence(), true).is_ok()
        );
    }

    #[test]
    fn toml_evidence_must_match_field_by_field() {
        let json = frozen_manifest();
        // The old substring check accepted a TOML that only mentioned status and the C2 hash
        let loose = format!(
            "[manifest]\nstatus = \"FROZEN\"\nfreeze_timestamp_utc = \"2026-09-17T00:00:00Z\"\n[freeze_evidence.{}]\nc2_sha256 = \"AAA\"\n",
            host_target_triple()
        );
        assert!(validate_freeze_manifest(&json, Some(&loose), &evidence(), true).is_err());
        for (field, bad) in [
            ("c3_sha256", "BBB"),
            ("source_fingerprint", "OTHER"),
            ("runtime_fingerprint", "OTHER"),
        ] {
            let mut run = evidence();
            match field {
                "c3_sha256" => run.c3_sha256 = bad.to_string(),
                "source_fingerprint" => run.source_fingerprint = bad.to_string(),
                _ => run.runtime_fingerprint = bad.to_string(),
            }
            let diverged_toml = rewrite_toml_freeze(
                "[manifest]\nstatus = \"X\"\nfreeze_timestamp_utc = \"\"\n",
                &run,
                "2026-09-17T00:00:00Z",
                host_target_triple(),
            );
            assert!(
                validate_freeze_manifest(&json, Some(&diverged_toml), &evidence(), true).is_err(),
                "TOML {} divergence must fail G15",
                field
            );
        }
        let other_time = rewrite_toml_freeze(
            "[manifest]\nstatus = \"X\"\nfreeze_timestamp_utc = \"\"\n",
            &evidence(),
            "2026-09-05T18:00:00Z",
            host_target_triple(),
        );
        assert!(validate_freeze_manifest(&json, Some(&other_time), &evidence(), true).is_err());
        let mut untimed = json.clone();
        untimed["freeze_timestamp_utc"] = serde_json::json!("");
        assert!(
            validate_freeze_manifest(&untimed, Some(&frozen_toml()), &evidence(), true).is_err()
        );
    }

    #[test]
    fn freeze_timestamp_is_derived_from_epoch() {
        assert_eq!(format_utc_timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_utc_timestamp(1_700_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(format_utc_timestamp(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(resolve_freeze_epoch(Some("1234"), Path::new(".")), 1234);
    }

    #[test]
    fn manifest_must_match_this_run() {
        let frozen = frozen_toml();
        let toml = frozen.as_str();
        let mut other_run = evidence();
        other_run.source_fingerprint = "CHANGED".to_string();
        assert!(
            validate_freeze_manifest(&frozen_manifest(), Some(toml), &other_run, true).is_err()
        );
        let mut diverged = evidence();
        diverged.c3_sha256 = "BBB".to_string();
        assert!(validate_freeze_manifest(&frozen_manifest(), Some(toml), &diverged, true).is_err());
        assert!(
            validate_freeze_manifest(&frozen_manifest(), Some(toml), &evidence(), false).is_err()
        );
        assert!(validate_freeze_manifest(
            &frozen_manifest(),
            Some("status = \"PENDING\""),
            &evidence(),
            true
        )
        .is_err());
    }

    #[test]
    fn toml_rewrite_sets_status_and_replaces_evidence() {
        let triple = host_target_triple();
        let original = "[manifest]\nstatus = \"PENDING_VERIFICATION\"\nfreeze_timestamp_utc = \"\"\n\n[freeze_evidence]\nc2_sha256 = \"OLD\"\n\n[abi]\nalignment = 8\n";
        let rewritten = rewrite_toml_freeze(original, &evidence(), "2026-09-17T00:00:00Z", triple);
        assert!(rewritten.contains("freeze_timestamp_utc = \"2026-09-17T00:00:00Z\""));
        assert!(rewritten.contains("status = \"FROZEN\""));
        assert!(!rewritten.contains("OLD") && !rewritten.contains("PENDING"));
        assert!(rewritten.contains("[abi]\nalignment = 8"));
        // the legacy flat table is gone, replaced by exactly one table for this target
        assert_eq!(rewritten.matches("[freeze_evidence]").count(), 0);
        assert_eq!(
            rewritten
                .matches(&format!("[freeze_evidence.{}]", triple))
                .count(),
            1
        );
        assert!(rewritten.contains("c2_sha256 = \"AAA\""));
    }

    #[test]
    fn rewrite_keeps_evidence_certified_for_other_targets() {
        // A freeze run on one host must never drop another host's certified evidence: the three
        // tier-1 targets are certified on three different machines into the same manifest.
        let other = if host_target_triple() == "x86_64-unknown-linux-gnu" {
            "x86_64-pc-windows-msvc"
        } else {
            "x86_64-unknown-linux-gnu"
        };
        let original = format!(
            "[manifest]\nstatus = \"FROZEN\"\nfreeze_timestamp_utc = \"\"\n\n[freeze_evidence.{}]\nc2_sha256 = \"THEIRS\"\n",
            other
        );
        let rewritten = rewrite_toml_freeze(
            &original,
            &evidence(),
            "2026-09-17T00:00:00Z",
            host_target_triple(),
        );
        assert!(
            rewritten.contains(&format!("[freeze_evidence.{}]", other))
                && rewritten.contains("THEIRS"),
            "another target's evidence must survive this target's freeze"
        );
        assert!(rewritten.contains(&format!("[freeze_evidence.{}]", host_target_triple())));
    }

    #[test]
    fn documentation_gate_checks_real_consistency() {
        let disk = vec!["a.sal".to_string(), "b.sal".to_string()];
        let manifest = serde_json::json!({
            "status": "PENDING_VERIFICATION",
            "self_hosting_inventory": [
                { "source_path": "compiler/stage3/a.sal" },
                { "source_path": "compiler/stage3/b.sal" },
                { "source_path": "crates/runtime.rs" }
            ]
        });
        assert!(
            verify_documentation_matches_source(&disk, &disk, Some(&manifest), &[], false, "")
                .is_empty()
        );
        let partial = vec!["a.sal".to_string()];
        assert!(!verify_documentation_matches_source(
            &disk,
            &partial,
            Some(&manifest),
            &[],
            false,
            ""
        )
        .is_empty());
        let claim = vec![(
            "V.md".to_string(),
            "Status: PASSED (100% Verification, Stage 3 Officially Frozen)".to_string(),
        )];
        assert!(!verify_documentation_matches_source(
            &disk,
            &disk,
            Some(&manifest),
            &claim,
            false,
            ""
        )
        .is_empty());
        let mut frozen = manifest.clone();
        frozen["status"] = serde_json::json!("FROZEN");
        assert!(
            verify_documentation_matches_source(&disk, &disk, Some(&frozen), &claim, true, "")
                .is_empty()
        );
        // A frozen claim needs the manifest to say FROZEN, not just passing gates
        assert!(!verify_documentation_matches_source(
            &disk,
            &disk,
            Some(&manifest),
            &claim,
            true,
            ""
        )
        .is_empty());
        assert!(
            !verify_documentation_matches_source(&disk, &disk, Some(&frozen), &[], false, "")
                .is_empty()
        );
        // With the manifest FROZEN, pending / not-frozen claims contradict it
        for pending in [
            "- **Status**: **PENDING VERIFICATION (not frozen)**",
            "| 16/16 Freeze Gates | 🔴 PENDING |",
        ] {
            let doc = vec![("S.md".to_string(), pending.to_string())];
            assert!(
                !verify_documentation_matches_source(&disk, &disk, Some(&frozen), &doc, true, "")
                    .is_empty(),
                "{}",
                pending
            );
            assert!(
                verify_documentation_matches_source(&disk, &disk, Some(&manifest), &doc, false, "")
                    .is_empty(),
                "{}",
                pending
            );
        }
        // Lines unrelated to the freeze are not state claims
        let unrelated = vec![(
            "R.md".to_string(),
            "| 36.1 | Package registry | PENDING |".to_string(),
        )];
        assert!(verify_documentation_matches_source(
            &disk,
            &disk,
            Some(&frozen),
            &unrelated,
            true,
            ""
        )
        .is_empty());
        // Any document quoting a stale C2/C3 hash fails; the current hash (any case) passes
        let current = "AB".repeat(32);
        let stale = vec![(
            "docs/X.md".to_string(),
            format!("C2 and C3 SHA {}", "CD".repeat(32)),
        )];
        assert!(!verify_documentation_matches_source(
            &disk,
            &disk,
            Some(&manifest),
            &stale,
            true,
            &current
        )
        .is_empty());
        let fresh = vec![(
            "docs/X.md".to_string(),
            format!("C2 = C3 = {}", current.to_lowercase()),
        )];
        assert!(verify_documentation_matches_source(
            &disk,
            &disk,
            Some(&manifest),
            &fresh,
            true,
            &current
        )
        .is_empty());
    }

    #[test]
    fn bootstrap_source_list_is_parsed_from_main() {
        let main = "    file_names = push<string>(file_names, \"tokens.sal\");\n    file_names = push<string>(file_names, \"ast.sal\");\n";
        assert_eq!(
            bootstrap_source_list(main),
            vec!["ast.sal".to_string(), "tokens.sal".to_string()]
        );
    }
}
