// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use salivo_backend::linker::{LinkerConfig, LinkerDriver};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::Instant;

fn get_linker_bin() -> PathBuf {
    LinkerDriver::new(LinkerConfig::default())
        .discover_linker()
        .unwrap()
}

fn calculate_sha256(content: &[u8]) -> String {
    let mut hasher = salivo_common::sha256::Sha256::new();
    hasher.update(content);
    hasher.finalize()
}

#[test]
#[ignore = "benchmark; run with --ignored"]
fn profile_linker_detailed_breakdown() {
    let _ws_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let linker_bin = get_linker_bin();

    let temp_dir = std::env::temp_dir().join("salivo_linker_prof");
    let _ = fs::remove_dir_all(&temp_dir);
    fs::create_dir_all(&temp_dir).unwrap();

    let dummy_obj = temp_dir.join("main.o");
    // Generate a minimal valid C object file using clang -c
    let dummy_c = temp_dir.join("main.c");
    fs::write(&dummy_c, "int main() { return 0; }").unwrap();

    let mut compile_cmd = Command::new(&linker_bin);
    compile_cmd
        .arg("-c")
        .arg(&dummy_c)
        .arg("-o")
        .arg(&dummy_obj);
    assert!(compile_cmd.status().unwrap().success());

    let out_exe = temp_dir.join("test_output.exe");

    let mut startup_times = Vec::new();
    let mut link_times = Vec::new();

    for _ in 0..10 {
        // 1. Clang process startup time (clang --version)
        let t1_start = Instant::now();
        let _ = Command::new(&linker_bin).arg("--version").output().unwrap();
        startup_times.push(t1_start.elapsed().as_secs_f64() * 1000.0);

        // 2. Clang link execution time
        let t2_start = Instant::now();
        let output = Command::new(&linker_bin)
            .arg(&dummy_obj)
            .arg("-o")
            .arg(&out_exe)
            .output()
            .unwrap();
        link_times.push(t2_start.elapsed().as_secs_f64() * 1000.0);
        assert!(output.status.success());
    }

    let min_start = startup_times.iter().cloned().fold(f64::INFINITY, f64::min);
    let med_start = {
        let mut v = startup_times.clone();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[v.len() / 2]
    };
    let max_start = startup_times
        .iter()
        .cloned()
        .fold(f64::NEG_INFINITY, f64::max);

    let min_link = link_times.iter().cloned().fold(f64::INFINITY, f64::min);
    let med_link = {
        let mut v = link_times.clone();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[v.len() / 2]
    };
    let max_link = link_times.iter().cloned().fold(f64::NEG_INFINITY, f64::max);

    println!("\n============================================================");
    println!("PHASE 1 LINKER DETAILED BREAKDOWN (10 RUNS)");
    println!("============================================================");
    println!(
        "1. Clang process startup: Min {:.2} ms | Med {:.2} ms | Max {:.2} ms",
        min_start, med_start, max_start
    );
    println!(
        "2. Full Clang Linking:    Min {:.2} ms | Med {:.2} ms | Max {:.2} ms",
        min_link, med_link, max_link
    );
    println!(
        "Estimated COFF/ELF write & symbol resolution: {:.2} ms",
        med_link - med_start
    );
}

#[test]
#[ignore = "benchmark; run with --ignored"]
fn profile_cached_executable_simulation() {
    // Cargo's path to the sf binary under test (correct name and extension on every OS)
    let sf_exe = PathBuf::from(env!("CARGO_BIN_EXE_sf"));
    let exe = std::env::consts::EXE_SUFFIX;
    // Windows needs the LLVM bin dir on PATH; elsewhere keep PATH as-is (native separator)
    let mut paths = Vec::<PathBuf>::new();
    if cfg!(target_os = "windows") {
        paths.push(PathBuf::from(r"C:\Program Files\LLVM\bin"));
    }
    if let Some(existing) = std::env::var_os("PATH") {
        paths.extend(std::env::split_paths(&existing));
    }
    let llvm_path = std::env::join_paths(paths).expect("failed to construct PATH");
    let sim_dir = std::env::temp_dir().join("salivo_sim_bench");
    fs::create_dir_all(&sim_dir).unwrap();
    let hello_path = sim_dir.join("hello.sal");
    if !hello_path.exists() {
        fs::write(
            &hello_path,
            "module hello;\nfunc main() -> int { outln(\"Hello, Salivo!\"); return 0; }\n",
        )
        .unwrap();
    }

    let source = fs::read_to_string(&hello_path).unwrap();
    let source_hash = calculate_sha256(source.as_bytes());

    let cache_dir = sim_dir.join("bin_cache");
    fs::create_dir_all(&cache_dir).unwrap();
    let cached_exe = cache_dir.join(format!("{}{}", &source_hash[..16], exe));

    // Run 1: First Run (Compile + Link + Cache)
    let t1_start = Instant::now();
    let _ = Command::new(&sf_exe)
        .arg("build")
        .arg(&hello_path)
        .current_dir(&sim_dir)
        .env("PATH", &llvm_path)
        .output()
        .unwrap();
    let built_exe = sim_dir.join("build").join(format!("hello{}", exe));
    if built_exe.exists() {
        let _ = fs::copy(&built_exe, &cached_exe);
    }
    let t1_cold = t1_start.elapsed().as_secs_f64() * 1000.0;

    // Run 2: Second Run (Cache Hit — Direct Executable Reuse)
    let t2_start = Instant::now();
    assert!(cached_exe.exists());
    let run2_out = Command::new(&cached_exe).output().unwrap();
    let t2_cache_hit = t2_start.elapsed().as_secs_f64() * 1000.0;
    assert!(run2_out.status.success());

    // Run 3: Third Run (Cache Hit)
    let t3_start = Instant::now();
    let run3_out = Command::new(&cached_exe).output().unwrap();
    let t3_cache_hit = t3_start.elapsed().as_secs_f64() * 1000.0;
    assert!(run3_out.status.success());

    println!("\n============================================================");
    println!("PHASE 3 CACHED EXECUTABLE SIMULATION RESULTS");
    println!("============================================================");
    println!("Run 1 (Cold — Compile + Link + Cache): {:.2} ms", t1_cold);
    println!(
        "Run 2 (Warm — Cached Executable Hit):   {:.2} ms",
        t2_cache_hit
    );
    println!(
        "Run 3 (Warm — Cached Executable Hit):   {:.2} ms",
        t3_cache_hit
    );
}
