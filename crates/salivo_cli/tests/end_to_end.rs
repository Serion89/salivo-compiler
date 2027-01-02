// SPDX-License-Identifier: FSL-1.1-ALv2
#[path = "common/stage3_compiler.rs"]
mod stage3_compiler;

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn llvm_path() -> String {
    let mut paths = Vec::<PathBuf>::new();

    if cfg!(target_os = "windows") {
        if let Ok(prefix) = std::env::var("LLVM_SYS_160_PREFIX") {
            paths.push(PathBuf::from(prefix).join("bin"));
        } else {
            paths.push(PathBuf::from(r"C:\Program Files\LLVM\bin"));
        }
    }

    if let Some(existing) = std::env::var_os("PATH") {
        paths.extend(std::env::split_paths(&existing));
    }

    std::env::join_paths(paths)
        .expect("failed to construct PATH")
        .to_string_lossy()
        .into_owned()
}

/// Programs that use a language feature the Stage 3 compiler does not support yet. sf no longer falls
/// back to the Rust pipeline, so these run on it explicitly until Stage 3 closes each gap;
/// remove a name when its gap is closed.
const STAGE3_GAPS: &[&str] = &[];
// A test named `rust_*` runs on the Rust pipeline (`--compiler rust`), which Salivo developers still use

fn run_test(test_name: &str, source: &str, expected_stdout: &str, expected_exit_code: i32) {
    run_test_with(
        test_name,
        source,
        expected_stdout,
        expected_exit_code,
        true,
        None,
    );
}

/// A program the Rust pipeline cannot take (`impl Drop`): only the Stage 3 compiler runs it, so the
/// Rust diagnostic commands are skipped
fn run_test_stage3(test_name: &str, source: &str, expected_stdout: &str, expected_exit_code: i32) {
    run_test_with(
        test_name,
        source,
        expected_stdout,
        expected_exit_code,
        false,
        None,
    );
}

/// Stage 3 program that must behave the same on the default LLVM backend and on Kiln (`SALIVO_BACKEND=kiln`)
fn run_test_stage3_both_backends(
    test_name: &str,
    source: &str,
    expected_stdout: &str,
    expected_exit_code: i32,
) {
    run_test_stage3(test_name, source, expected_stdout, expected_exit_code);
    run_test_with(
        &format!("{}_kiln", test_name),
        source,
        expected_stdout,
        expected_exit_code,
        false,
        Some("kiln"),
    );
}

fn run_test_with(
    test_name: &str,
    source: &str,
    expected_stdout: &str,
    expected_exit_code: i32,
    rust_front_end: bool,
    backend: Option<&str>,
) {
    let test_dir = std::env::temp_dir().join(format!(
        "salivo_test_dir_{}_{}",
        std::process::id(),
        test_name
    ));
    fs::create_dir_all(&test_dir).unwrap();
    let test_file = test_dir.join(format!("{}.sal", test_name));
    fs::write(&test_file, source).unwrap();
    let llvm_path = llvm_path();
    if rust_front_end {
        // Test basic diagnostic commands
        let commands = ["tokens", "ast", "hir", "mir", "ssa", "ir"];
        for cmd_str in &commands {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_sf"));
            let output = cmd
                .env("PATH", &llvm_path)
                .arg(cmd_str)
                .arg(&test_file)
                // Stage 3 has no MIR dump
                .args(if *cmd_str == "mir" {
                    &["--compiler", "rust"][..]
                } else {
                    &[]
                })
                .output()
                .unwrap();
            if !output.status.success() {
                panic!(
                    "{} failed on {}\nSTDOUT: {}\nSTDERR: {}",
                    cmd_str,
                    test_name,
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                );
            }
        }

        // Test check command
        let output = Command::new(env!("CARGO_BIN_EXE_sf"))
            .env("PATH", &llvm_path)
            .arg("check")
            .arg(&test_file)
            .output()
            .unwrap();
        assert!(output.status.success(), "check failed on {}", test_name);

        let mut cmd = Command::new(env!("CARGO_BIN_EXE_sf"));
        let output = cmd
            .env("PATH", &llvm_path)
            .arg("ir")
            .arg(&test_file)
            .output()
            .unwrap();
        println!("IR:\n{}", String::from_utf8_lossy(&output.stdout));
        println!("ERR:\n{}", String::from_utf8_lossy(&output.stderr));
    }

    // Test run command
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_sf"));
    cmd.env("PATH", &llvm_path)
        .env(
            "SALIVO_COMPILER",
            if STAGE3_GAPS.contains(&test_name) || test_name.starts_with("rust_") {
                "rust"
            } else {
                "stage3"
            },
        )
        .arg("run")
        .arg(&test_file);
    if let Some(backend) = backend {
        cmd.env("SALIVO_BACKEND", backend);
    }

    let output = cmd.output().expect("Failed to execute sf run");

    // Normalize Windows CRLF so expected output compares identically on every OS
    let stdout = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&output.stderr);

    // Cleanup
    let _ = fs::remove_dir_all(&test_dir);

    // Compare
    let exit_code = output.status.code().unwrap_or(-1);

    if exit_code != expected_exit_code || stdout.trim() != expected_stdout.trim() {
        println!("Test: {}", test_name);
        println!("STDOUT:\n{}", stdout);
        println!("STDERR:\n{}", stderr);
        assert_eq!(stdout.trim(), expected_stdout.trim(), "Stdout mismatch");
        assert_eq!(exit_code, expected_exit_code, "Exit code mismatch");
    }
}

fn assert_compile_error(test_name: &str, source: &str) {
    let test_dir = std::env::temp_dir().join(format!(
        "salivo_test_dir_{}_{}",
        std::process::id(),
        test_name
    ));
    fs::create_dir_all(&test_dir).unwrap();
    let test_file = test_dir.join(format!("{}.sal", test_name));
    fs::write(&test_file, source).unwrap();

    let llvm_path = llvm_path();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_sf"));
    let output = cmd
        .env("PATH", &llvm_path)
        .arg("check")
        .arg(&test_file)
        .output()
        .unwrap();

    let _ = fs::remove_dir_all(&test_dir);

    assert!(
        !output.status.success(),
        "check should have failed on {}",
        test_name
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Error"),
        "Missing 'Error' in output: {}",
        stderr
    );
    // Stage 3 reports `(path/to/<name>.sal:LINE:COLUMN)`
    let loc = format!("{}.sal:", test_name);
    assert!(
        stderr.find(&loc).map_or(false, |i| stderr[i + loc.len()..]
            .starts_with(|c: char| c.is_ascii_digit())),
        "Missing source location in diagnostic: {}",
        stderr
    );
}

fn run_test_with_error(test_name: &str, src: &str, expected_error: &str) {
    let test_dir = std::env::temp_dir().join(format!(
        "salivo_test_dir_{}_{}",
        std::process::id(),
        test_name
    ));
    fs::create_dir_all(&test_dir).unwrap();
    let test_file = test_dir.join(format!("{}.sal", test_name));
    fs::write(&test_file, src).unwrap();

    let llvm_path = llvm_path();

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_sf"));
    let output = cmd
        .env("PATH", &llvm_path)
        .arg("check")
        .arg(&test_file)
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);

    let _ = fs::remove_file(&test_file);

    assert!(
        !output.status.success(),
        "Test {} succeeded but was expected to fail",
        test_name
    );
    assert!(
        stderr.contains(expected_error),
        "Test {} did not contain expected error: {}. Found: {}",
        test_name,
        expected_error,
        stderr
    );
}

#[test]
fn test_01_empty_program() {
    let src = "><salivo.std.math;
func main() -> int { return 0; }";
    run_test("empty", src, "", 0); // Exits 0 by default when main has void return or ends
}

#[test]
fn test_02_hello_world() {
    let src = r#"
><salivo.std.io

><salivo.std.math;
func main() -> int {
    outln("Hello, World!");
    return 0;
}
"#;
    run_test("hello_world", src, "Hello, World!", 0);
}

#[test]
fn test_03_variables() {
    let src = r#"
><salivo.std.io

><salivo.std.math;
func main() -> int {
    int i = 42;
    float f = 3.14;
    bool b = true;
    string s = "test";
    
    if b {
        return i;
    }
    return 0;
}
"#;
    run_test("variables", src, "", 42);
}

#[test]
fn test_04_arithmetic() {
    let src = r#"
><salivo.std.math;
func main() -> int {
    int a = 10;
    int b = 3;
    int sum = a + b; // 13
    int diff = a - b; // 7
    int prod = a * b; // 30
    int q = a / b; // 3
    int rem = a % b; // 1
    
    return sum + diff + prod + q + rem; // 13 + 7 + 30 + 3 + 1 = 54
}
"#;
    run_test("arithmetic", src, "", 54);
}

#[test]
fn test_04_div_by_zero_runtime_panic() {
    let src = r#"
><salivo.std.math;
func get_zero(x: int) -> int {
    return x - 1;
}

func main() -> int {
    int a = 77;
    int b = get_zero(1);
    int c = a / b;
    return c;
}
"#;
    run_test(
        "div_by_zero",
        src,
        "panic: runtime panic: integer division by zero",
        1,
    );
}

#[test]
fn test_04_strength_reduction_keeps_signed_semantics() {
    // Stage 3 rewrites `% 2^k` / `/ 2^k` into a mask / shift only for values proven non-negative:
    // ring() and masked() are rewritten, mixed() and down() (negative values) must not be
    let src = r#"
func pick(x: int) -> int { return x - 50; }
func ring(n: int) -> int {
    let mut idx = 0;
    let mut sum = 0;
    let mut i = 0;
    while (i < n) {
        idx = (idx + 7) % 1024;
        sum = sum + idx;
        i = i + 1;
    }
    return sum;
}
func mixed(n: int) -> int {
    let mut acc = 0;
    let mut i = 0;
    while (i < n) {
        let v = pick(i);
        acc = acc + v % 8 + v / 4;
        i = i + 1;
    }
    return acc;
}
func down(n: int) -> int {
    let mut x = 100;
    let mut t = 0;
    let mut i = 0;
    while (i < n) {
        x = x - 3;
        t = t + x % 16 + x / 8;
        i = i + 1;
    }
    return t;
}
func masked(n: int) -> int {
    let mut t = 0;
    let mut i = 0;
    while (i < n) {
        let m = pick(i) & 255;
        t = t + m % 32 + m / 2;
        i = i + 1;
    }
    return t;
}
func main() -> int {
    let r = ring(1000);
    let m = mixed(100);
    let d = down(80);
    let k = masked(300);
    outln($"{r} {m} {d} {k}");
    return 0;
}
"#;
    run_test("strength_reduction", src, "502156 -14 -313 25948", 0);
}

#[test]
fn test_04_no_wrap_flags_keep_wrapping_semantics() {
    // Stage 3 marks `i + 1` under `i < n` and `i - 1` under `i > 0` as non-wrapping (nsw); edge(),
    // wrapLe() and step() increment past i64::MAX or carry no usable bound and must still wrap
    let src = r#"
func up(n: int) -> int {
    let mut s = 0;
    for (let mut i = 0; i < n; i = i + 1) {
        s = s + i;
    }
    return s;
}
func edge(start: int) -> int {
    let mut j = start;
    let mut c = 0;
    while (j >= start) {
        c = c + 1;
        j = j + 1;
        if (c > 3) { break; }
    }
    return c;
}
func wrapLe(start: int) -> int {
    let mut j = start;
    let mut c = 0;
    while (j <= 9223372036854775807) {
        j = j + 1;
        c = c + 1;
        if (c > 5) { break; }
    }
    return j;
}
func downTo(n: int) -> int {
    let mut i = n;
    let mut t = 0;
    while (i > 0) {
        i = i - 1;
        t = t + i;
    }
    return t;
}
func step(n: int) -> int {
    let mut i = 0;
    let mut c = 0;
    while (i < n) {
        i = i + 3;
        c = c + 1;
    }
    return c;
}
func main() -> int {
    let big = 9223372036854775806;
    let a = up(1000);
    let b = edge(big);
    let c = wrapLe(big - 1);
    let d = downTo(10);
    let e = step(10);
    let w = big + 1 + 1;
    outln($"{a} {b} {c} {d} {e} {w}");
    return 0;
}
"#;
    run_test(
        "no_wrap_flags",
        src,
        "499500 2 -9223372036854775805 45 4 -9223372036854775808",
        0,
    );
}

#[test]
fn test_04_mod_by_zero_runtime_panic() {
    let src = r#"
><salivo.std.math;
func get_zero(x: int) -> int {
    return x - 1;
}

func main() -> int {
    int a = 53;
    int b = get_zero(1);
    int c = a % b;
    return c;
}
"#;
    run_test(
        "mod_by_zero",
        src,
        "panic: runtime panic: integer modulo by zero",
        1,
    );
}

#[test]
fn test_05_comparisons() {
    let src = r#"
><salivo.std.math;
func main() -> int {
    int a = 5;
    int b = 10;
    int score = 0;
    
    if a == 5 { score = score + 1; }
    if a != b { score = score + 1; }
    if a < b { score = score + 1; }
    if a <= 5 { score = score + 1; }
    if b > a { score = score + 1; }
    if b >= 10 { score = score + 1; }
    
    return score; // Should be 6
}
"#;
    run_test("comparisons", src, "", 6);
}

#[test]
fn test_06_if_else() {
    let src = r#"
><salivo.std.math;
func main() -> int {
    int result = 0;
    if false {
        result = 1;
    } else if false {
        result = 2;
    } else {
        result = 3;
    }
    return result;
}
"#;
    run_test("if_else", src, "", 3);
}

#[test]
fn test_07_while_loops() {
    let src = r#"
><salivo.std.math;
func main() -> int {
    int sum = 0;
    int i = 0;
    while i < 5 {
        sum = sum + i;
        i = i + 1;
    }
    return sum; // 0 + 1 + 2 + 3 + 4 = 10
}
"#;
    run_test("while_loops", src, "", 10);
}

#[test]
fn test_08_functions() {
    let src = r#"
func add(int x, int y) -> int {
    return x + y;
}

func nested_call() -> int {
    return add(add(1, 2), add(3, 4));
}

><salivo.std.math;
func main() -> int {
    return nested_call(); // 1+2 + 3+4 = 10
}
"#;
    run_test("functions", src, "", 10);
}

#[test]
fn test_09_recursion() {
    let src = r#"
func factorial(int n) -> int {
    if n <= 1 {
        return 1;
    }
    return n * factorial(n - 1);
}

><salivo.std.math;
func main() -> int {
    return factorial(5); // 120
}
"#;
    run_test("recursion", src, "", 120);
}

#[test]
#[ignore = "Arrays are not fully supported yet"]
fn test_10_arrays() {
    let src = r#"
><salivo.std.math;
func main() -> int {
    int[] arr = [1, 2, 3, 4, 5];
    int sum = 0;
    int i = 0;

    while i < 5 {
        sum = sum + arr[i];
        i = i + 1;
    }
    return sum; // 15
}
"#;
    run_test("arrays", src, "", 15);
}
#[test]
fn test_21_async_await() {
    // async func + await compile to runtime tasks (Stage 36.1); await yields Result<int, AioError>
    let src = r#"
><salivo.std.runtime::{runtimeCreate, runtimeRun, runtimeShutdown, runtimeJoin, runtimeDestroy};

async func compute(x: int) -> int {
    return x * 2;
}

func root(arg: int) -> int {
    let r = await compute(21);
    if (!r.is_ok) { return 1; }
    outln($"value {r.value}");
    return r.value;
}

pub func main() -> int {
    let rt = runtimeCreate(2).value;
    let v = runtimeRun(rt, root, 0);
    let s = runtimeShutdown(rt);
    let j = runtimeJoin(rt, 5000);
    let d = runtimeDestroy(rt);
    return v.value;
}
"#;
    run_test("async_await", src, "value 42", 42);
}

#[test]
fn test_22_async_runtime() {
    // nested awaits, several parameters and a string argument
    let src = r#"
><salivo.std.runtime::{runtimeCreate, runtimeRun, runtimeShutdown, runtimeJoin, runtimeDestroy};

async func doubleVal(x: int) -> int {
    return x * 2;
}

async func complexCompute(label: string, bump: int) -> int {
    let a = await doubleVal(10);
    let b = await doubleVal(a.value);
    return b.value + bump + len(label);
}

func root(arg: int) -> int {
    let res = await complexCompute("ab", 2);
    return res.value;
}

pub func main() -> int {
    let rt = runtimeCreate(2).value;
    let v = runtimeRun(rt, root, 0);
    let s = runtimeShutdown(rt);
    let j = runtimeJoin(rt, 5000);
    let d = runtimeDestroy(rt);
    outln($"result {v.value}");
    return v.value;
}
"#;
    run_test("async_runtime", src, "result 44", 44);
}

#[test]
fn test_21b_async_rejects_unsupported_parameter() {
    let src = r#"
async func bad(v: float) -> int {
    return 0;
}

pub func main() -> int {
    return 0;
}
"#;
    run_test_with_error(
        "async_bad_param",
        src,
        "async parameters must be int, bool or string",
    );
}

#[test]
fn test_11_diagnostics() {
    let src = r#"
func main() {
    int x = "not an int";
}
"#;
    assert_compile_error("diagnostics", src);
}

#[test]
fn test_12_std_math() {
    let src = r#"
module main;
><salivo.std.math;
func main() -> int {
    outln("Testing Math Module...");
    
    int val = math.abs(-5);
    if val != 5 {
        return 1;
    }
    
    int min_v = math.min(10, 20);
    if min_v != 10 {
        return 1;
    }
    
    int max_v = math.max(10, 20);
    if max_v != 20 {
        return 1;
    }
    
    int clamp_v = math.clamp(50, 0, 100);
    if clamp_v != 50 {
        return 1;
    }
    
    int clamp_over = math.clamp(150, 0, 100);
    if clamp_over != 100 {
        return 1;
    }
    
    return 0;
}
"#;
    run_test("std_math", src, "Testing Math Module...\n", 0);
}

#[test]
#[ignore = "Structs are not fully supported yet"]
fn test_13_std_option() {
    let src = r#"
><salivo.std.math;
func main() -> int {
    outln("Testing Option Module...");
    
    int some_v = option_int_some(42);
    if !option_int_is_some(some_v) {
        return 1;
    }
    if option_int_is_none(some_v) {
        return 1;
    }
    
    int val = option_int_unwrap(some_v);
    if val != 42 {
        return 1;
    }
    
    int none_v = option_int_none();
    if !option_int_is_none(none_v) {
        return 1;
    }
    if option_int_is_some(none_v) {
        return 1;
    }
    
    int default_val = option_int_unwrap_or(none_v, 100);
    if default_val != 100 {
        return 1;
    }
    
    return 0;
}
"#;
    run_test("std_option", src, "Testing Option Module...\n", 0);
}

#[test]
#[ignore = "Structs are not fully supported yet"]
fn test_14_std_result() {
    let src = r#"
><salivo.std.math;
func main() -> int {
    outln("Testing Result Module...");
    
    int ok_v = result_int_ok(200);
    if !result_int_is_ok(ok_v) {
        return 1;
    }
    if result_int_is_err(ok_v) {
        return 1;
    }
    
    int val = result_int_unwrap(ok_v);
    if val != 200 {
        return 1;
    }
    
    int err_v = result_int_err("Network failure");
    if !result_int_is_err(err_v) {
        return 1;
    }
    if result_int_is_ok(err_v) {
        return 1;
    }
    
    return 0;
}
"#;
    run_test("std_result", src, "Testing Result Module...\n", 0);
}

#[test]
fn test_15_traits() {
    let src = r#"
trait Math {
    func square(self) -> int;
    func twice(self) -> int;
}

impl Math for int {
    func square(self) -> int {
        return self * self;
    }
    func twice(self) -> int {
        return self + self;
    }
}

func check_math<T: Math>(T val) -> int {
    if val.square() != 25 { return 1; }
    if val.twice() != 10 { return 2; }
    return 0;
}

><salivo.std.math;
func main() -> int {
    outln("Testing Traits...");
    
    int v = 5;
    
    return check_math(v);
}
"#;
    run_test("traits", src, "Testing Traits...\n", 0);
}

#[test]
fn test_16_trait_defaults() {
    let src = r#"
trait Math {
    func square(self) -> int;
    func twice(self) -> int {
        return self + self;
    }
}

// Implements square, inherits twice
impl Math for int {
    func square(self) -> int {
        return self * self;
    }
}

trait Formatter {
    func format(self) -> int {
        return 100;
    }
}

// Implements format (overrides default)
impl Formatter for int {
    func format(self) -> int {
        return 200;
    }
}
func check_math<T: Math>(T val) -> int {
    if val.square() != 25 { return 1; }
    if val.twice() != 10 { return 2; }
    return 0;
}

func check_formatter<T: Formatter>(T val) -> int {
    if val.format() != 200 { return 3; }
    return 0;
}

><salivo.std.math;
func main() -> int {
    outln("Testing Default Traits...");
    
    int v = 5;
    
    int math_res = check_math(v);
    if math_res != 0 { return math_res; }
    
    int format_res = check_formatter(v);
    if format_res != 0 { return format_res; }
    
    return 0;
}
"#;
    run_test("trait_defaults", src, "Testing Default Traits...\n", 0);
}

#[test]
fn test_17_associated_types() {
    let src = r#"
trait Iterator {
    type Item;
    func next(self) -> Self::Item;
}

impl Iterator for int {
    type Item = int;
    
    func next(self) -> int {
        return 42;
    }
}

func get_next<T: Iterator>(T iter) -> T::Item {
    return iter.next();
}

><salivo.std.math;
func main() -> int {
    outln("Testing Associated Types...");
    
    int iter = 0;
    
    int val1 = iter.next();
    if val1 != 42 { return 1; }
    
    int val2 = get_next(iter);
    if val2 != 42 { return 2; }
    
    return 0;
}
"#;
    run_test("associated_types", src, "Testing Associated Types...\n", 0);
}

#[test]
fn test_18_recursive_associated_types() {
    let src = r#"
trait Recursive {
    type Item;
}

impl Recursive for int {
    type Item = Self::Item;
}

><salivo.std.math;
func main() -> int {
    return 0;
}
"#;
    run_test_with_error(
        "recursive_associated_types",
        src,
        "SEM081: associated type 'Item' refers to itself: it is defined as Self::Item",
    );
}

#[test]
fn test_19_multiple_associated_types() {
    let src = r#"
trait Map {
    type Key;
    type Value;
    func get(self, Self::Key k) -> Self::Value;
}

impl Map for int {
    type Key = string;
    type Value = int;
    
    func get(self, string k) -> int {
        return self + 10;
    }
}

func get_value<T: Map>(T map, T::Key key) -> T::Value {
    return map.get(key);
}

><salivo.std.math;
func main() -> int {
    int m = 32;
    int val = get_value(m, "hello");
    if val != 42 { return 1; }
    
    return 0;
}
"#;
    run_test("multiple_associated_types", src, "", 0);
}

#[test]
fn test_20_nested_associated_types() {
    let src = r#"
trait Iterator {
    type Item;
    func next(self) -> Self::Item;
}

impl Iterator for int {
    type Item = int;
    
    func next(self) -> int {
        return self + 5;
    }
}

func identity<T>(T x) -> T {
    return x;
}

func get_and_wrap<T: Iterator>(T iter) -> T::Item {
    int result = identity(iter.next());
    return result;
}

><salivo.std.math;
func main() -> int {
    int iter = 37;
    int result = get_and_wrap(iter);
    
    if result != 42 { return 1; }
    return 0;
}
"#;
    run_test("nested_associated_types", src, "", 0);
}

#[test]
fn test_pattern_matching() {
    let src = r#"
func match_number(int x) -> int {
    int res = match x {
        1 => 10,
        2 => 20,
        _ => x * 100, // tests wildcard and fallback
    };
    return res;
}

><salivo.std.math;
func main() -> int {
    if match_number(1) != 10 { return 1; }
    if match_number(2) != 20 { return 2; }
    if match_number(5) != 500 { return 3; }
    
    bool flag = true;
    int code = match flag {
        true => 100,
        _ => 200,
    };
    if code != 100 { return 4; }
    
    return 0;
}
"#;
    run_test("pattern_matching", src, "", 0);
}
#[test]
fn test_range_patterns() {
    let src = r#"
func matchrange(int x) -> int {
    return match x {
        0..9 => 1,
        10..=20 => 2,
        _ => 3,
    };
}

func matchcharrange(char c) -> int {
    return match c {
        'a'..='z' => 1,
        'A'..='Z' => 2,
        '0'..='9' => 3,
        _ => 4,
    };
}

><salivo.std.math;
func main() -> int {
    if matchrange(5) != 1 { return 1; }
    if matchrange(15) != 2 { return 2; }
    if matchrange(20) != 2 { return 3; }
    if matchrange(21) != 3 { return 4; }
    
    if matchcharrange('g') != 1 { return 5; }
    if matchcharrange('G') != 2 { return 6; }
    if matchcharrange('5') != 3 { return 7; }
    if matchcharrange('!') != 4 { return 8; }
    
    return 0;
}
"#;
    run_test("range_patterns", src, "", 0);
}

#[test]
fn test_module_cycles() {
    let src = r#"
module a;
><b;

module b;
><c;

module c;
><a;

func main() -> int { return 0; }
"#;
    run_test_with_error(
        "module_cycles",
        src,
        "SEM044: circular module dependency: a -> b -> c -> a",
    );
}

#[test]
fn test_duplicate_modules() {
    let src = r#"
module data;
module data;

func main() -> int { return 0; }
"#;
    run_test_with_error(
        "duplicate_modules",
        src,
        "SEM043: duplicate module declaration 'data'",
    );
}

#[test]
fn test_duplicate_imports() {
    let src = r#"
module main;
><math as m;
><io as m;

func main() -> int { return 0; }
"#;
    run_test_with_error(
        "duplicate_imports",
        src,
        "SEM082: duplicate import alias 'm' in this module",
    );
}

#[test]
fn test_private_access() {
    let src = r#"
module secret;
func hidden() -> int { return 42; }

module main;
><secret;
func main() -> int { return secret.hidden(); }
"#;
    run_test_with_error(
        "private_access",
        src,
        "SEM075: 'hidden' is private in module 'secret'",
    );
}

#[test]
fn test_29_real_strings() {
    let source = r#"
module main;

func main() -> int {
    let s = "  hello world  ";
    let trimmed = trim(s);
    let l = len(trimmed);
    let sub = slice(trimmed, 0, 5);
    outln(sub);
    return l;
}
"#;
    run_test("real_strings", source, "hello\n", 11);
}

#[test]
fn test_30_real_math_advanced() {
    let source = r#"
module main;
><salivo.std.math;

func main() -> int {
    let a = math.abs(-42);
    let p = math.pow(2, 5);
    let m1 = math.min(100, 200);
    let m2 = math.max(100, 200);
    let c = math.clamp(150, 0, 50);
    outln("math_ok");
    // Unix exit codes are 8-bit (424 % 256 = 168): print the result and exit 0 instead
    let result = a + p + m1 + m2 + c; // 42 + 32 + 100 + 200 + 50 = 424
    outln(result);
    return 0;
}
"#;
    run_test("real_math_advanced", source, "math_ok\n424\n", 0);
}

#[test]
fn test_31_real_time_clock() {
    let source = r#"
module main;
><salivo.std.time;

func main() -> int {
    let t1 = time.now();
    let d1 = time.fromms(1000);
    let d2 = time.fromms(500);
    let sum = time.addduration(d1, d2);
    outln("time_ok");
    return sum.seconds; // 1 + 0.5 = 1.5 -> 1 sec
}
"#;
    run_test("real_time_clock", source, "time_ok\n", 1);
}

#[test]
fn test_32_real_process_cwd() {
    let source = r#"
module main;
><salivo.std.process;

func main() -> int {
    let cwd = process.cwd();
    if (cwd != "") {
        outln("cwd_ok");
        return 0;
    }
    return 1;
}
"#;
    run_test("real_process_cwd", source, "cwd_ok\n", 0);
}

#[test]
fn test_33_real_net_dns() {
    let source = r#"
module main;
><salivo.std.net;

func main() -> int {
    let ip = net.parseip("127.0.0.1");
    outln("dns_ok");
    return ip.octet1 + ip.octet4; // 127 + 1 = 128
}
"#;
    run_test("real_net_dns", source, "dns_ok\n", 128);
}

// ---- release bug-hunt regressions (bug02, 03, 08, 09, 10, 12, 14, 15, 18, 20) ----

#[test]
fn test_40_exponent_literals_slice_and_converters() {
    let source = r#"
module main;
><salivo.std.core::{outln};

func main() -> int {
    let f = 3.99;
    let k = 7;
    let b = true;
    let s = "42";
    let i = f:int;
    let kf = k:float;
    outln($"{i} {kf} {b:str} {s:int} {f:int} {k:float}");
    outln(b:str);
    let big = 1.5e3;
    let small = 25E-2;
    let plain = 1.0e3;
    outln($"{big} {small} {plain}");
    let w = "hello world";
    outln($"[{w:slice(0, 5)}] [{w:slice(6, 11):upper}]");
    return 0;
}
"#;
    run_test(
        "exponent_slice_converters",
        source,
        "3 7.000000 true 42 3 7.000000
true
1500.000000 0.250000 1000.000000
[hello] [WORLD]
",
        0,
    );
}

#[test]
fn test_41_camel_case_collection_wrappers_and_string_btree() {
    let source = r#"
module main;
><salivo.std.core::{outln};
><salivo.std.collections::{stackNew, stackPush, stackPop, heapNew, heapPush, heapPop, btreeNew, btreeput, btreelen, btreelookup};

func main() -> int {
    let mut s = stackNew<int>();
    s = stackPush<int>(s, 4);
    let top = stackPop<int>(s);
    outln(top.value);
    let mut h = heapNew<int>();
    h = heapPush<int>(h, 5);
    h = heapPush<int>(h, 9);
    let best = heapPop<int>(h);
    outln(best.value);
    let mut bt = btreeNew<string, int>();
    bt = btreeput<string, int>(bt, "b", 2);
    bt = btreeput<string, int>(bt, "a", 1);
    let mut k = "x";
    k = k + "y";
    bt = btreeput<string, int>(bt, k, 9);
    bt = btreeput<string, int>(bt, "a", 10);
    outln(btreelen<string, int>(bt));
    outln(btreelookup<string, int>(bt, "a").value);
    outln(btreelookup<string, int>(bt, "xy").value);
    outln(btreelookup<string, int>(bt, "zz").is_some);
    return 0;
}
"#;
    run_test(
        "camel_wrappers_btree",
        source,
        "4
9
3
10
9
false
",
        0,
    );
}

#[test]
fn test_42_map_remove_keeps_lookups_correct_and_fast() {
    // 20000 removes from a 80000-entry map took 26 s when each remove dropped the lookup index
    let source = r#"
module main;
><salivo.std.core::{outln};
><salivo.std.collections::{put, lookup, mapNew, mapRemove, maplen};

func main() -> int {
    let mut m = mapNew<int, int>();
    for (let mut i = 0; i < 80000; i = i + 1) { m = put<int, int>(m, i * 7, i); }
    for (let mut i = 0; i < 80000; i = i + 4) { m = mapRemove<int, int>(m, ((i * 37) % 80000) * 7); }
    let mut present = 0;
    let mut bad = 0;
    for (let mut i = 0; i < 80000; i = i + 1) {
        let r = lookup<int, int>(m, i * 7);
        if (r.is_some) {
            present = present + 1;
            if (r.value != i) { bad = bad + 1; }
        }
    }
    outln(present);
    outln(bad);
    outln(maplen<int, int>(m));
    let mut s = mapNew<string, int>();
    for (let mut i = 0; i < 200; i = i + 1) { s = put<string, int>(s, "key" + intstr(i), i); }
    for (let mut i = 0; i < 200; i = i + 2) { s = mapRemove<string, int>(s, "key" + intstr(i)); }
    let mut sp = 0;
    for (let mut i = 0; i < 200; i = i + 1) {
        if (lookup<string, int>(s, "key" + intstr(i)).is_some) { sp = sp + 1; }
    }
    outln(sp);
    return 0;
}
"#;
    run_test(
        "map_remove_index",
        source,
        "60000
0
60000
100
",
        0,
    );
}

#[test]
fn test_43_function_end_paths() {
    let source = r#"
module main;
><salivo.std.core::{outln};

func early(a: int) -> int {
    if (a > 100) { return 1; } else { return 2; }
}

func forever(a: int) -> int {
    while (true) {
        if (a > 3) { return a; }
        a = a + 1;
    }
}

func tail(a: int) -> int {
    match a {
        1 => 10,
        _ => 20,
    }
}

func main() -> int {
    outln($"{early(5)} {forever(0)} {tail(1)}");
    return 0;
}
"#;
    run_test(
        "function_end_paths",
        source,
        "2 4 10
",
        0,
    );
}

#[test]
fn test_44_missing_return_is_an_error() {
    let src = r#"
module main;
func f(a: int) -> int {
    if (a > 100) { return 1; }
}
func main() -> int { return f(5); }
"#;
    run_test_with_error("missing_return", src, "SEM056");
}

#[test]
fn test_45_import_of_unknown_module_is_an_error() {
    let src = r#"
module main;
><salivo.std.nothere::{foo};
func main() -> int { return 0; }
"#;
    run_test_with_error(
        "import_unknown_module",
        src,
        "SEM047: unresolved import 'salivo.std.nothere': there is no standard library module 'nothere'",
    );
}

#[test]
fn test_46_import_of_unknown_symbol_is_an_error() {
    let src = r#"
module main;
><salivo.std.core::{doesNotExist};
func main() -> int { return 0; }
"#;
    run_test_with_error(
        "import_unknown_symbol",
        src,
        "Module 'salivo.std.core' has no symbol 'doesNotExist'",
    );
}

#[test]
fn test_47_import_of_private_symbol_is_an_error() {
    let src = r#"
module secret;
func hidden() -> int { return 42; }
pub func shown() -> int { return 1; }

module main;
><secret::{hidden, shown};
func main() -> int { return hidden() + shown(); }
"#;
    run_test_with_error(
        "import_private_symbol",
        src,
        "SEM075: cannot import private symbol 'hidden' from module 'secret'",
    );
}

#[test]
fn test_48_bug04_slice_negative_start_and_bounds() {
    let src = r#"
module main;
><salivo.std.core::{outln};

func main() -> int {
    let s = "hello world";
    let norm = s:slice(0, 5);
    let neg_start = s:slice(-3, 4);
    let past_end = s:slice(6, 99);
    let empty_rev = s:slice(4, 2);
    let both_neg = s:slice(-5, -1);
    outln($"[{norm}] [{neg_start}] [{past_end}] [{empty_rev}] [{both_neg}] {neg_start:len}");
    return 0;
}
"#;
    run_test(
        "bug04_slice_bounds",
        src,
        "[hello] [hell] [world] [] [] 4\n",
        0,
    );
}

#[test]
fn test_49_bug16_bug17_big_loop_strings_and_sha256() {
    let src = r#"
module main;
><salivo.std.core::{outln};
><salivo.std.strings::{len};
><salivo.std.crypto::{sha256Hex};

func build(n: int) -> string {
    let mut out = "";
    let mut i = 0;
    while (i < n) {
        out = out + "ab";
        i = i + 1;
    }
    return out;
}

func main() -> int {
    let h = build(200000);
    outln($"{len(h)} {sha256Hex(h)}");
    return 0;
}
"#;
    run_test(
        "bug16_17_big_loop_string",
        src,
        "400000 32d0c2b3bab60063363f453931e409677c44379a0a4d9908cf7f6679c8d48985\n",
        0,
    );
}

#[test]
fn test_50_oom_panic_str_alloc() {
    let ok_src = r#"
module main;
><salivo.std.core::{outln};
><salivo.std.mem::{allocate, deallocate, writebyte};
><salivo.std.strings::{StrSlice};

func main() -> int {
    let p = allocate(8, 8);
    writebyte(p, 0, 111);
    writebyte(p, 1, 107);
    let v = StrSlice { ptr: p, len: 2 };
    outln($"{v}");
    deallocate(p, 8, 8);
    return 0;
}
"#;
    run_test("oom_str_alloc_ok", ok_src, "ok\n", 0);

    let oom_src = r#"
module main;
><salivo.std.core::{outln};
><salivo.std.mem::{allocate};
><salivo.std.strings::{StrSlice};

func main() -> int {
    let p = allocate(16, 8);
    let v = StrSlice { ptr: p, len: 4611686018427387905 };
    outln($"{v}");
    return 0;
}
"#;
    run_test("oom_str_alloc_panic", oom_src, "panic: out of memory", 1);
}

#[test]
fn test_51_bug09_10_14_valid_module_and_pub_imports() {
    let src = r#"
module helper;
pub struct Acc { total: int }
pub func add(a: int, b: int) -> int { return a + b; }
func hidden() -> int { return 99; }

module main;
><salivo.std.core::{outln};
><salivo.std.collections::{vecNew, push, veclen};
><helper::{Acc, add};

func main() -> int {
    let a = Acc { total: add(4, 5) };
    let mut v = vecNew<int>();
    v = push<int>(v, a.total);
    outln($"{a.total} {veclen<int>(v)}");
    return 0;
}
"#;
    run_test("bug09_10_14_valid_imports", src, "9 1\n", 0);
}

#[test]
fn test_52_bug15_invalid_converter_is_an_error() {
    let src = r#"
module main;
><salivo.std.core::{outln};
func main() -> int {
    let b = true;
    outln($"{b:float}");
    return 0;
}
"#;
    assert_compile_error("bug15_invalid_converter", src);
}

#[test]
fn test_53_bug02_bug03_invalid_exponent_and_slice_is_an_error() {
    let bad_exp = r#"
module main;
func main() -> int {
    let x = 1.0e;
    return 0;
}
"#;
    assert_compile_error("bug02_invalid_exponent", bad_exp);

    let bad_slice = r#"
module main;
><salivo.std.core::{outln};
func main() -> int {
    let s = "hello";
    outln($"{s:slice(0)}");
    return 0;
}
"#;
    assert_compile_error("bug03_invalid_slice_arity", bad_slice);
}

#[test]
fn test_54_dr1_immutable_let_is_an_error() {
    let assign_plain = r#"
module main;
><salivo.std.core::{outln};
func main() -> int {
    let x = 5;
    x = 6;
    outln($"{x}");
    return 0;
}
"#;
    run_test_with_error(
        "dr1_assign_plain_let",
        assign_plain,
        "'x' is reassigned here but declared immutable: declare it 'let mut x' (declared on line 5)",
    );

    let compound_plain = r#"
module main;
func main() -> int {
    let x = 5;
    x += 2;
    return x;
}
"#;
    run_test_with_error(
        "dr1_compound_plain_let",
        compound_plain,
        "'x' is reassigned here but declared immutable: declare it 'let mut x' (declared on line 4)",
    );

    let push_plain = r#"
module main;
><salivo.std.collections::{vecNew, push};
func main() -> int {
    let v = vecNew<int>();
    v = push<int>(v, 1);
    return 0;
}
"#;
    run_test_with_error(
        "dr1_push_plain_let",
        push_plain,
        "'v' is reassigned here but declared immutable: declare it 'let mut v' (declared on line 5)",
    );
}

#[test]
fn test_55_dr1_mut_fields_push_shadowing_allowed() {
    let src = r#"
module main;
><salivo.std.core::{outln};
><salivo.std.collections::{vecNew, push, get, veclen};

struct BoxVal { val: int }

func main() -> int {
    let mut a = 1;
    a = 2;
    a += 3;
    let mut p = BoxVal { val: 10 };
    p.val = 20;
    let mut v = vecNew<int>();
    v = push<int>(v, 42);
    let mut shadow_outer = 7;
    if (true) {
        let shadow_outer = 9;
        outln($"{shadow_outer}");
    }
    shadow_outer = 8;
    outln($"{a} {p.val} {veclen<int>(v)} {get<int>(v, 0)} {shadow_outer}");
    return 0;
}
"#;
    run_test("dr1_mut_fields_push_shadowing", src, "9\n5 20 1 42 8\n", 0);
}

#[test]
fn test_56_edge_a_field_write_through_plain_let_is_an_error() {
    let src = r#"
module main;
><salivo.std.core::{outln};
struct Pair { a: int, b: int }
func main() -> int {
    let p = Pair { a: 1, b: 2 };
    p.a = 7;
    outln($"{p.a}");
    return 0;
}
"#;
    run_test_with_error(
        "edge_a_field_write_plain_let",
        src,
        "a field of 'p' is assigned here but 'p' is declared immutable: declare it 'let mut p' (declared on line 6)",
    );
}

#[test]
fn test_57_edge_a_struct_literal_missing_field_is_an_error() {
    let src = r#"
module main;
><salivo.std.core::{outln};
struct Pair { a: int, b: int }
func main() -> int {
    let p = Pair { a: 1 };
    outln($"{p.a}");
    return 0;
}
"#;
    run_test_with_error(
        "edge_a_missing_field",
        src,
        "SEM025: struct literal 'Pair' is missing field 'b'",
    );
}

#[test]
fn test_58_edge_a_duplicate_enum_variant_is_an_error() {
    let src = r#"
module main;
enum Color { Red, Green, Red }
func main() -> int {
    return 0;
}
"#;
    run_test_with_error(
        "edge_a_duplicate_variant",
        src,
        "SEM026: duplicate variant 'Red' in enum 'Color'",
    );
}

#[test]
fn test_59_edge_a_trait_method_on_enum_value() {
    let src = r#"
module main;
><salivo.std.core::{outln};

pub trait Animal {
    func name(self) -> string;
    func legs(self) -> int;
}
pub enum Kind { Dog, Bird }
impl Animal for Kind {
    func name(self) -> string { return "kind"; }
    func legs(self) -> int { return 4; }
}

func describe<T: Animal>(x: T) -> string {
    return x.name();
}

func main() -> int {
    let k = Kind::Dog;
    outln(k.name());
    outln($"{k.legs()}");
    outln(describe<Kind>(k));
    return 0;
}
"#;
    run_test("edge_a_enum_trait_method", src, "kind\n4\nkind\n", 0);
}

#[test]
fn test_60_edge_a_generic_function_reuses_struct_parameter_names() {
    let src = r#"
module main;
><salivo.std.core::{outln};

pub struct Pair<A, B> { first: A, second: B }

func swap<A, B>(p: Pair<A, B>) -> Pair<B, A> {
    return Pair<B, A> { first: p.second, second: p.first };
}

func main() -> int {
    let q = swap<int, string>(Pair<int, string> { first: 7, second: "s" });
    outln($"{q.first} {q.second}");
    return 0;
}
"#;
    run_test("edge_a_swap_same_param_names", src, "s 7\n", 0);
}

#[test]
fn test_61_module_named_like_a_package_runs_main() {
    // A module name starting with `salivo` once namespaced the program like a package: its `main`
    // became `salivoapp__main` and the program exited 0 without running
    let src = r#"
module salivoapp;
><salivo.std.core::{outln};

func main() -> int {
    outln("ran");
    return 0;
}
"#;
    run_test("module_named_like_package", src, "ran\n", 0);
}

#[test]
fn test_62_untyped_vec_get_keeps_float_elements() {
    // get(v, i) without type arguments once typed a Vec<float> element as int, so float arithmetic
    // converted its bit pattern by value
    let src = r#"
module main;
><salivo.std.core::{outln};
><salivo.std.collections::{vecNew, push, get};

func main() -> int {
    let mut v = vecNew<float>();
    v = push<float>(v, 2.5);
    let mut s = 1.5;
    s = s + get(v, 0);
    outln($"{s} {1.5 + get(v, 0)}");
    return 0;
}
"#;
    run_test("untyped_vec_get_float", src, "4.000000 4.000000\n", 0);
}

#[test]
fn test_63_user_display_in_string_concat_does_not_leak() {
    // `"p=" + p` with a user `display` returning a String: the String the call returns and the C string copied
    // from it are both released, and a String function returning a concatenation owns that buffer. 1000 rounds
    // may leave at most the one live temporary the final measurement itself allocates.
    let src = r#"
module main;
><salivo.std.core::{outln, Display};
><salivo.std.convert::{intstr};
><salivo.std.mem::{activeAllocations};

pub struct P { int x; }

impl Display for P {
    pub func display(self) -> String {
        return "P(" + intstr(self.x) + ")";
    }
}

pub func main() -> int {
    let p = P { x: 7 };
    let mut i = 0;
    let mut n = 0;
    let before = activeAllocations();
    while (i < 1000) {
        let s = "p=" + p;
        n = n + len(s);
        i = i + 1;
    }
    outln($"{n}");
    if (activeAllocations() - before > 2) { return 1; }
    return 0;
}
"#;
    run_test("display_concat_no_leak", src, "6000\n", 0);
}

#[test]
fn test_64_format_keeps_embedded_nul() {
    // `let name = format!(...)` read by its length is a String built from the byte counts of its parts, so a
    // NUL inside a String or StrSlice argument is neither cut off nor measured with strlen. Formatting the same
    // String twice must keep both copies intact, and 500 rounds must not leak.
    let src = r#"
module main;
><salivo.std.core::{outln, assertEq};
><salivo.std.convert::{intstr};
><salivo.std.mem::{activeAllocations, readbyte};
><salivo.std.strings::{String, stringNew, pushStr, pushByte, asStr};

pub func main() -> int {
    let mut s = stringNew();
    s = pushStr(s, "ab");
    s = pushByte(s, 0);
    s = pushStr(s, "cd");

    let first = format!("<{}|{}>", s, s);
    assertEq(first.len, 13, "first length");
    assertEq(readbyte(first.ptr, 3), 0, "NUL after ab in the first copy");
    assertEq(readbyte(first.ptr, 4), 99, "c follows the NUL in the first copy");
    assertEq(readbyte(first.ptr, 9), 0, "NUL after ab in the second copy");
    assertEq(readbyte(first.ptr, 13), 0, "terminator");

    let slice = asStr(s);
    let second = format!("{}-{}-{}", slice, 42, true);
    assertEq(second.len, 5 + 1 + 2 + 1 + 4, "second length");
    assertEq(readbyte(second.ptr, 2), 0, "NUL in the StrSlice part");
    assertEq(readbyte(second.ptr, 3), 99, "byte after the NUL");

    let before = activeAllocations();
    let mut i = 0;
    let mut n = 0;
    while (i < 500) {
        let t = format!("{}{}", s, i);
        n = n + t.len;
        i = i + 1;
    }
    outln(intstr(n));
    if (activeAllocations() - before > 2) { return 1; }
    return 0;
}
"#;
    // 5 bytes of s per round plus the digits of 0..499 (10 + 180 + 1200)
    run_test("format_keeps_embedded_nul", src, "3890\n", 0);
}

#[test]
fn test_65_slice_over_struct_vec() {
    let src = r#"
module main;
><salivo.std.core::{assertEq, outln, Option, some};
><salivo.std.convert::{intstr};
><salivo.std.mem::{activeAllocations, alloczero, dealloc, strideof, fromrawparts, sliceget, sliceset, moveval, drop, Slice};
><salivo.std.collections::{Vec, vecNew, push, veclen, toslice};
><salivo.std.strings::{String, stringNew, pushStr};

global let drop_count = 0;

pub struct Named {
    int id;
    String name;
}

pub struct Res {
    int id;
}

impl Drop for Res {
    func drop(self) {
        drop_count = drop_count + 1;
    }
}

pub struct Pt {
    int x;
    int y;
}

pub struct Rec {
    int id;
    String name;
    Vec<String> words;
    Option<Pt> at;
}

pub func makeTag(int odd) -> String {
    let mut s = stringNew();
    s = pushStr(s, "elem");
    if (odd != 0) {
        s = pushStr(s, "-odd");
    }
    return s;
}

pub func testSlotString() -> int {
    let mut v: Vec<Named> = vecNew<Named>();
    let mut k = 0;
    while (k < 4) {
        v = push<Named>(v, Named { id: k, name: makeTag(0) });
        k = k + 1;
    }
    let sl: Slice<Named> = toslice<Named>(v);
    let before = activeAllocations();
    let mut i = 0;
    let mut sum = 0;
    while (i < 1000) {
        let idx = i % 4;
        sliceset<Named>(sl, idx, Named { id: 100 + i, name: makeTag(i % 2) });
        let got = sliceget<Named>(sl, idx);
        sum = sum + got.id + got.name.len;
        i = i + 1;
    }
    if (sum != 605500) { return 3; }
    if (activeAllocations() - before > 2) { return 1; }
    let last = sliceget<Named>(sl, 3);
    outln("slot_string: " + intstr(last.id) + " " + intstr(last.name.len));
    return 0;
}

pub func runDropLoop() -> int {
    let mut v: Vec<Res> = vecNew<Res>();
    v = push<Res>(v, Res { id: 0 });
    v = push<Res>(v, Res { id: 1 });
    v = push<Res>(v, Res { id: 2 });
    let sl: Slice<Res> = toslice<Res>(v);
    let mut i = 0;
    while (i < 100) {
        sliceset<Res>(sl, i % 3, Res { id: 10 + i });
        i = i + 1;
    }
    let got = sliceget<Res>(sl, 0);
    return got.id;
}

pub func rawOwningOnce() -> int {
    let stride = strideof<Rec>();
    let addr = alloczero(2 * stride, 8);
    let s: Slice<Rec> = fromrawparts<Rec>(addr, 2);
    let mut i = 0;
    while (i < 2) {
        let name: String = stringNew();
        let mut words = vecNew<String>();
        words = push<String>(words, stringNew());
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

pub func main() -> int {
    if (testSlotString() != 0) { return 1; }

    let got_id = runDropLoop();
    assertEq(drop_count, 103, "expected 3 + 100 Res drops");
    outln("slot_drop: " + intstr(drop_count) + " " + intstr(got_id));

    let before_raw = activeAllocations();
    let mut iter = 0;
    let mut total = 0;
    while (iter < 200) {
        total = rawOwningOnce();
        iter = iter + 1;
    }
    if (activeAllocations() - before_raw > 2) { return 2; }
    outln("raw_inline: " + intstr(total));
    return 0;
}
"#;
    run_test_stage3(
        "slice_over_struct_vec",
        src,
        "slot_string: 1099 8\nslot_drop: 103 109\nraw_inline: 7\n",
        0,
    );
}

#[test]
fn test_66_generic_temp_field_then_if() {
    // `idBox<bool>(true).val` leaves a temporary generic struct that is freed after its last use. In main
    // that use is the branch condition, so the free has to come before the `br` (LLVM rejects code after
    // a terminator). The temporary must still be freed exactly once: 1000 rounds leave no allocation behind.
    let src = r#"
module main;
><salivo.std.core::{outln};
><salivo.std.convert::{intstr};
><salivo.std.mem::{activeAllocations};

pub struct Boxed<T> { T val; }

pub func idBox<T>(x: T) -> Boxed<T> {
    return Boxed<T> { val: x };
}

func main() -> int {
    let before = activeAllocations();
    let mut acc = 10;
    let b = idBox<bool>(true).val;
    if (b) { acc = acc + 5; }
    let mut i = 0;
    while (i < 1000) {
        let c = idBox<bool>(true).val;
        if (c) { acc = acc + 1; }
        i = i + 1;
    }
    outln(intstr(acc));
    if (activeAllocations() - before != 0) { return 1; }
    return 0;
}
"#;
    run_test("generic_temp_field_then_if", src, "1015\n", 0);
}

#[test]
fn test_67_float_ieee_compare() {
    // IEEE 754: `!=` is true when either side is NaN, `==` and `<` are false, and -0.0 equals 0.0.
    let src = r#"
module main;
><salivo.std.core::{outln};
><salivo.std.convert::{intstr};

func divf(a: float, b: float) -> float { return a / b; }
func bit(b: bool) -> int {
    if (b) { return 1; }
    return 0;
}

func main() -> int {
    let nanv = divf(0.0, 0.0);
    let nz = -0.0;
    let ne = bit(nanv != nanv);
    let eq = bit(nanv == nanv);
    let zero = bit(nz == 0.0);
    let lt = bit(nanv < 1.0);
    outln(intstr(ne) + " " + intstr(eq) + " " + intstr(zero) + " " + intstr(lt));
    return 0;
}
"#;
    run_test("float_ieee_compare", src, "1 0 1 0\n", 0);
}

#[test]
fn test_68_rust_int_min_div_neg_one() {
    // INT_MIN / -1 and INT_MIN % -1 wrap (INT_MIN and 0) instead of reaching the undefined `sdiv`/`srem`
    let src = r#"
module main;
><salivo.std.core::{outln};
><salivo.std.convert::{intstr};

func sdiv(a: int, b: int) -> int { return a / b; }
func srem(a: int, b: int) -> int { return a % b; }

func main() -> int {
    let imin = -9223372036854775807 - 1;
    outln(intstr(sdiv(imin, -1)) + " " + intstr(srem(imin, -1)) + " " + intstr(sdiv(-7, -1)) + " " + intstr(srem(7, -1)));
    return 0;
}
"#;
    run_test(
        "rust_int_min_div_neg_one",
        src,
        "-9223372036854775808 0 7 0\n",
        0,
    );
}

#[test]
fn test_69_rust_float_ieee_and_folded_branch_phi() {
    // `!=` on floats is `une`; and a branch folded to a jump must drop the phi input of the edge it
    // removed (`nz == 0` is always true here, the merge must see the `then` value)
    let src = r#"
module main;
><salivo.std.core::{outln};
><salivo.std.convert::{intstr};

func divf(a: float, b: float) -> float { return a / b; }

func main() -> int {
    let nz = -0.0;
    let nanv = divf(0.0, 0.0);
    let mut flags = 0;
    if (nanv != nanv) { flags = flags + 1; }
    if (nz == 0.0) { flags = flags + 2; }
    let k = 0;
    let mut n = 0;
    if (k == 0) { n = n + 2; }
    outln(intstr(flags) + " " + intstr(n));
    return 0;
}
"#;
    run_test("rust_float_ieee_and_folded_branch_phi", src, "3 2\n", 0);
}

#[test]
fn test_70_rust_mutex_guarded_global_counter() {
    // A global read inside a loop that locks, calls and stores it is not loop-invariant: hoisting its load
    // made each thread add 1 instead of 250
    let src = r#"
module main;
><salivo.std.core::{outln};
><salivo.std.convert::{intstr};
><salivo.std.thread::{Thread, spawnwith, join};
><salivo.std.sync::{Mutex, MutexGuard, mutex, lock, unlock};

global let g_mtx_id = 0;
global let g_shared = 0;
func bump(n: int) -> int {
    let m = Mutex { id: g_mtx_id };
    let mut i = 0;
    while (i < n) {
        let g = lock(m);
        g_shared = g_shared + 1;
        unlock(g);
        i = i + 1;
    }
    return 0;
}
func main() -> int {
    g_mtx_id = mutex().id;
    let t1 = spawnwith(bump, 250);
    let t2 = spawnwith(bump, 250);
    join(t1);
    join(t2);
    outln(intstr(g_shared));
    return 0;
}
"#;
    run_test("rust_mutex_guarded_global_counter", src, "500\n", 0);
}

#[test]
fn test_70b_rust_channel_try_receive() {
    // std.sync declares the runtime function with `extern "c"`; an empty channel gives none and never waits
    let src = r#"
module main;
><salivo.std.core::{outln, Option};
><salivo.std.convert::{intstr};
><salivo.std.sync::{Channel, Sender, Receiver, channel, sender, receiver, send, tryrecv};

func main() -> int {
    let ch = channel();
    let s = sender(ch);
    let r = receiver(ch);
    let a = tryrecv(r);
    if (a.is_some) { outln("full"); } else { outln("empty"); }
    send(s, 0 - 7);
    let b = tryrecv(r);
    if (b.is_some) { outln(intstr(b.value)); }
    let c = tryrecv(r);
    if (c.is_some) { outln("full"); } else { outln("empty"); }
    return 0;
}
"#;
    run_test("rust_channel_try_receive", src, "empty\n-7\nempty\n", 0);
}

#[test]
fn test_71_rust_global_string_initializer() {
    // `global let g = "init"` keeps its text: the literal is wrapped into the String the readers load
    let src = r#"
module main;
><salivo.std.core::{outln};

global let g_str = "init";

func main() -> int {
    g_str = g_str + "!!";
    outln(g_str);
    return 0;
}
"#;
    run_test("rust_global_string_initializer", src, "init!!\n", 0);
}

#[test]
fn test_72_rust_enum_payload_with_string_field() {
    // A struct-variant payload holding a string literal is a { String, int } the match arm reads back
    let src = r#"
module main;
><salivo.std.core::{outln};
><salivo.std.convert::{intstr};

pub enum Expr {
    Num { int v; },
    Tag { string name; int w; }
}

func evalExpr(e: Expr) -> int {
    return match e {
        Expr::Num { v } if v > 10 => v * 2,
        Expr::Num { v } => v + 1,
        Expr::Tag { name, w } => w + 100
    };
}

func main() -> int {
    outln(intstr(evalExpr(Expr::Tag { name: "ok", w: 5 })));
    return 0;
}
"#;
    run_test("rust_enum_payload_with_string_field", src, "105\n", 0);
}

#[test]
fn test_73_scope_exit_drop_after_if_chain_with_returning_arms() {
    // A local declared in a loop body is dropped at the end of the body. The `else if` chain whose last two
    // arms return leaves a dead merge block behind: it must not hide `r` from the live merge that follows
    let src = r#"
module main;
><salivo.std.core::{Result, ok, err, outln};
struct Pair { string s; int n; }
func step(n: int) -> Result<Pair, string> { return ok<Pair, string>(Pair { s: "a", n: n + 1 }); }
func loopFn(limit: int) -> Result<int, string> {
    let mut i = 0;
    while (true) {
        if (i >= limit) { return ok<int, string>(i); }
        let r = step(i);
        if (!r.is_ok) { return err<int, string>(r.error); }
        i = r.value.n;
        if (i == 2) { i = i + 1; }
        else if (i == 5) { return ok<int, string>(i); }
        else { return err<int, string>("bad"); }
    }
    return ok<int, string>(i);
}
func main() -> int {
    let x = loopFn(3);
    if (x.is_ok) { outln("ok"); } else { outln(x.error); }
    let y = loopFn(0);
    if (y.is_ok) { outln("ok"); } else { outln(y.error); }
    return 0;
}
"#;
    run_test_stage3_both_backends(
        "drop_after_if_chain_with_returning_arms",
        src,
        "bad\nok\n",
        0,
    );
}

#[test]
fn test_74_file_builtin_error_is_an_io_error() {
    // readStr / writeStr / appendStr return std.io's Result<_, IoError>: `.error.message` and `.error.kind`
    // resolve against IoError (not Result<string,string>) and the messages match the Rust pipeline
    let src = r#"
module main;
><salivo.std.core::{Result, ok, err, outln};
><salivo.std.convert::{intstr};
><salivo.std.io::{readStr, writeStr, appendStr, IoErrorKind};
><salivo.std.mem::{activeAllocations};

func helper(s: string) -> Result<string, string> {
    return ok<string, string>(s);
}
func load(p: string) -> Result<string, string> {
    let h = helper(p);
    if (!h.is_ok) { return err<string, string>(h.error); }
    let rf = readStr(p);
    if (!rf.is_ok) { return err<string, string>(rf.error.message); }
    return ok<string, string>(rf.value);
}
func kindOf(p: string) -> int {
    let rf = readStr(p);
    if (rf.is_ok) { return 99; }
    let e = rf.error;
    if (e.kind == IoErrorKind::NotFound) { return 1; }
    return 2;
}
func writeMsg() -> string {
    let w = writeStr("no_such_dir_xyz/a.txt", "x");
    if (w.is_ok) { return "ok"; }
    return w.error.message;
}
func appendMsg() -> string {
    let w = appendStr("no_such_dir_xyz/a.txt", "x");
    if (w.is_ok) { return "ok"; }
    return w.error.message;
}
func main() -> int {
    let r = load("no_such_file.txt");
    if (!r.is_ok) { outln(r.error); }
    outln(intstr(kindOf("no_such_file.txt")));
    outln(writeMsg());
    outln(appendMsg());
    // the first round settles the runtime's one-off allocations; the second must not allocate anything that stays
    let mut round = 0;
    let mut before = 0;
    while (round < 2) {
        before = activeAllocations();
        let mut i = 0;
        while (i < 1000) {
            let a = load("no_such_file.txt");
            let b = writeMsg();
            let c = kindOf("no_such_file.txt");
            i = i + 1;
        }
        round = round + 1;
    }
    if (activeAllocations() - before != 0) { outln("leak"); return 1; }
    return 0;
}
"#;
    run_test_stage3_both_backends(
        "file_builtin_error_is_an_io_error",
        src,
        "Failed to open file\n1\nFailed to create file\nFailed to open file for appending\n",
        0,
    );
}

#[test]
fn test_75_field_moved_out_of_a_result_payload_is_not_freed_with_it() {
    // `Outer { xs: r.value.xs }` in a returned result moves the Vec out of `r`: the destructor of `r` must
    // skip it (no use after free) and still free the rest (no leak): the same for an Option payload, a
    // nested struct, a string field and a field returned directly
    let src = r#"
module main;
><salivo.std.core::{Result, Option, ok, err, some, none, outln};
><salivo.std.convert::{intstr};
><salivo.std.mem::{activeAllocations};
><salivo.std.collections::{Vec, vecNew, push, get};

struct Inner { Vec<string> xs; }
struct Outer { Vec<string> xs; }
struct Deep { Inner inner; string name; }
struct Named { string name; Vec<string> xs; }

func makeInner() -> Result<Inner, string> {
    let mut v = vecNew<string>();
    v = push<string>(v, "hello");
    return ok<Inner, string>(Inner { xs: v });
}
func makeOpt() -> Option<Inner> {
    let mut v = vecNew<string>();
    v = push<string>(v, "opt");
    return some<Inner>(Inner { xs: v });
}
func makeDeep() -> Result<Deep, string> {
    let mut v = vecNew<string>();
    v = push<string>(v, "deep");
    return ok<Deep, string>(Deep { inner: Inner { xs: v }, name: "nm" });
}
func shapeResult() -> Result<Outer, string> {
    let r = makeInner();
    if (!r.is_ok) { return err<Outer, string>(r.error); }
    return ok<Outer, string>(Outer { xs: r.value.xs });
}
func shapeOption() -> Option<Outer> {
    let r = makeOpt();
    if (!r.is_some) { return none<Outer>(); }
    return some<Outer>(Outer { xs: r.value.xs });
}
func shapeNested() -> Result<Outer, string> {
    let r = makeDeep();
    if (!r.is_ok) { return err<Outer, string>(r.error); }
    return ok<Outer, string>(Outer { xs: r.value.inner.xs });
}
func shapeString() -> Result<string, string> {
    let r = makeDeep();
    if (!r.is_ok) { return err<string, string>(r.error); }
    return ok<string, string>(r.value.name);
}
func shapeNamed() -> Result<Named, string> {
    let r = makeDeep();
    if (!r.is_ok) { return err<Named, string>(r.error); }
    return ok<Named, string>(Named { name: r.value.name, xs: r.value.inner.xs });
}
func shapeVec() -> Result<Vec<string>, string> {
    let r = makeInner();
    if (!r.is_ok) { return err<Vec<string>, string>(r.error); }
    return ok<Vec<string>, string>(r.value.xs);
}

func main() -> int {
    let o = shapeResult();
    if (o.is_ok) { outln(get<string>(o.value.xs, 0)); }
    let mut bad = 0;
    let mut i = 0;
    let before = activeAllocations();
    while (i < 1000) {
        let a = shapeResult();
        if (a.is_ok) { if (get<string>(a.value.xs, 0) != "hello") { bad = bad + 1; } }
        let b = shapeOption();
        if (b.is_some) { if (get<string>(b.value.xs, 0) != "opt") { bad = bad + 1; } }
        let c = shapeNested();
        if (c.is_ok) { if (get<string>(c.value.xs, 0) != "deep") { bad = bad + 1; } }
        let d = shapeString();
        if (d.is_ok) { if (d.value != "nm") { bad = bad + 1; } }
        let e = shapeNamed();
        if (e.is_ok) { if (e.value.name != "nm" || get<string>(e.value.xs, 0) != "deep") { bad = bad + 1; } }
        let f = shapeVec();
        if (f.is_ok) { if (get<string>(f.value, 0) != "hello") { bad = bad + 1; } }
        i = i + 1;
    }
    outln("bad " + intstr(bad));
    if (activeAllocations() - before != 0) { outln("leak"); return 1; }
    return 0;
}
"#;
    run_test_stage3_both_backends(
        "field_moved_out_of_result_payload",
        src,
        "hello\nbad 0\n",
        0,
    );
}

#[test]
fn test_76_struct_field_named_like_a_library_function() {
    // std.io declares `stdout()`: the renaming that keeps std functions apart from C library symbols must not
    // rename the `stdout` field of std.process's ProcessResult (its accesses keep their text), nor a field of
    // the program's own struct named like a function it declares
    let src = r#"
module main;
><salivo.std.core::{outln};
><salivo.std.io::{readStr};
><salivo.std.process::{ProcessResult, run};

struct Capture { int code; string stdout; }
func stdout() -> int { return 3; }

func main() -> int {
    let pr = run("echo hi");
    if (len(pr.stdout) > 0) { outln("captured"); }
    let c = Capture { code: stdout(), stdout: "own" };
    outln(c.stdout);
    return c.code - 3;
}
"#;
    run_test_stage3_both_backends(
        "struct_field_named_like_a_library_function",
        src,
        "captured\nown\n",
        0,
    );
}

#[test]
fn test_77_field_moves_in_any_block_arm_loop_or_let() {
    // A field read out of an owning local that is consumed as a value moves wherever the read is: in a block
    // other than the return, in one arm of an if, in a loop body, or bound by a let first. The holder's
    // destructor skips the cleared slot; the receiver owns it: no use after free, no leak (second round)
    let src = r#"module main;
><salivo.std.core::{Result, Option, ok, err, some, none, outln};
><salivo.std.convert::{intstr};
><salivo.std.mem::{activeAllocations};
><salivo.std.collections::{Vec, vecNew, push, get};

struct Inner { Vec<string> xs; }
struct Outer { Vec<string> xs; }
struct Deep { Inner inner; string name; }

func makeInner() -> Result<Inner, string> {
    let mut v = vecNew<string>();
    v = push<string>(v, "hello");
    return ok<Inner, string>(Inner { xs: v });
}

// move in a block other than the return
func otherBlock(flag: int) -> Result<Outer, string> {
    let r = makeInner();
    if (!r.is_ok) { return err<Outer, string>(r.error); }
    let mut keep = 0;
    if (flag > 0) { keep = 1; }
    let o = Outer { xs: r.value.xs };
    if (keep == 1) { return ok<Outer, string>(o); }
    return ok<Outer, string>(o);
}
// one arm moves, the other does not
func oneArm(flag: int) -> Result<Outer, string> {
    let r = makeInner();
    if (!r.is_ok) { return err<Outer, string>(r.error); }
    if (flag > 0) {
        return ok<Outer, string>(Outer { xs: r.value.xs });
    } else {
        return err<Outer, string>("none");
    }
}
// move inside a loop body (owner declared inside the loop)
func inLoop(n: int) -> int {
    let mut total = 0;
    let mut i = 0;
    while (i < n) {
        let r = makeInner();
        if (r.is_ok) {
            let o = Outer { xs: r.value.xs };
            total = total + len(get<string>(o.xs, 0));
        }
        i = i + 1;
    }
    return total;
}
// let x = r.value.xs; use x; return it
func viaLet() -> Result<Vec<string>, string> {
    let r = makeInner();
    if (!r.is_ok) { return err<Vec<string>, string>(r.error); }
    let x = r.value.xs;
    let first = get<string>(x, 0);
    if (len(first) == 0) { return err<Vec<string>, string>("empty"); }
    return ok<Vec<string>, string>(x);
}
// let x = r.value.xs; use x; not returned (x owned, freed at scope end; r skips it)
func viaLetLocal() -> int {
    let r = makeInner();
    if (!r.is_ok) { return 0; }
    let x = r.value.xs;
    return len(get<string>(x, 0));
}
func main() -> int {
    let mut bad = 0;
    let mut round = 0;
    let mut b0 = 0;
    while (round < 2) {
        b0 = activeAllocations();
        let mut i = 0;
        while (i < 1000) {
            let a = otherBlock(1);
            if (a.is_ok) { if (get<string>(a.value.xs, 0) != "hello") { bad = bad + 1; } }
            let b = oneArm(1);
            if (b.is_ok) { if (get<string>(b.value.xs, 0) != "hello") { bad = bad + 1; } }
            let c = oneArm(0);
            if (c.is_ok) { bad = bad + 1; }
            if (inLoop(3) != 15) { bad = bad + 1; }
            let d = viaLet();
            if (d.is_ok) { if (get<string>(d.value, 0) != "hello") { bad = bad + 1; } }
            if (viaLetLocal() != 5) { bad = bad + 1; }
            i = i + 1;
        }
        round = round + 1;
    }
    outln("bad " + intstr(bad));
    if (activeAllocations() - b0 != 0) { outln("leak"); return 1; }
    return 0;
}
"#;
    run_test_stage3_both_backends(
        "field_moves_in_any_block_arm_loop_or_let",
        src,
        "bad 0\n",
        0,
    );
}

#[test]
fn test_78_selective_import_picks_its_module_among_same_named_std_functions() {
    // std.fs and std.io both declare `open` and `File`: the name a program imports from std.io is the one
    // it calls, whatever other std module it also imports
    let src = r#"
module main;
><salivo.std.core::{outln, Result};
><salivo.std.fs::{pathExists};
><salivo.std.io::{open, IoError};

func main() -> int {
    let f = open("nonexistent_file_for_test_78");
    if (f.is_ok) { outln("opened"); return 1; }
    outln(f.error.message);
    if (pathExists("nonexistent_file_for_test_78")) { return 2; }
    return 0;
}
"#;
    run_test_stage3_both_backends(
        "selective_import_picks_its_module",
        src,
        "Failed to open file\n",
        0,
    );
}

#[test]
fn test_79_vec_of_structs_with_owned_fields_get_set_do_not_alias() {
    // A struct element with owning fields (here two Vec<string>) is a value in its Vec: a get is a copy the
    // reader owns, so a struct built from it and set back into the same slot (case A), or a slot shifted
    // into another (case B, insertion sort), neither frees a buffer a live value still holds nor leaves a
    // dangling view (B7)
    let src = r#"
module main;
><salivo.std.core::{outln};
><salivo.std.collections::{Vec, vecNew, push, get, set};

struct Node {
    string name;
    Vec<string> deps;
    Vec<string> feats;
}

func main() -> int {
    // Case A: get + set aliasing the same Vec<string> field back into the same slot
    let mut nodes = vecNew<Node>();
    let mut fs = vecNew<string>();
    fs = push<string>(fs, "extra");
    nodes = push<Node>(nodes, Node { name: "root", deps: vecNew<string>(), feats: fs });
    let nd = get<Node>(nodes, 0);
    let mut ds = vecNew<string>();
    ds = push<string>(ds, "left");
    set<Node>(nodes, 0, Node { name: nd.name, deps: ds, feats: nd.feats });
    let nd2 = get<Node>(nodes, 0);
    outln("A:" + get<string>(nd2.feats, 0));

    // Case B: insertion-sort shift set<Node>(v, 1, get<Node>(v, 0))
    let mut list = vecNew<Node>();
    let mut f0 = vecNew<string>(); f0 = push<string>(f0, "z_feat");
    let mut f1 = vecNew<string>(); f1 = push<string>(f1, "a_feat");
    list = push<Node>(list, Node { name: "z", deps: vecNew<string>(), feats: f0 });
    list = push<Node>(list, Node { name: "a", deps: vecNew<string>(), feats: f1 });
    let key = get<Node>(list, 1);
    set<Node>(list, 1, get<Node>(list, 0));
    set<Node>(list, 0, key);
    outln("B:" + get<string>(get<Node>(list, 0).feats, 0) + "," + get<string>(get<Node>(list, 1).feats, 0));
    return 0;
}
"#;
    run_test_stage3_both_backends(
        "vec_of_owning_structs_get_set",
        src,
        "A:extra\nB:a_feat,z_feat\n",
        0,
    );
}

#[test]
fn test_80_vec_of_structs_with_owned_fields_get_set_do_not_leak() {
    // The cases of test 79 in a loop, with an allocation probe: copies made by get are owned and freed
    // (activeAllocations delta 0 over 1000 iterations, twice), and no value is corrupted on the way
    let src = r#"
module main;
><salivo.std.core::{outln};
><salivo.std.convert::{intstr};
><salivo.std.mem::{activeAllocations};
><salivo.std.collections::{Vec, vecNew, push, get, set, veclen};

struct Node {
    string name;
    Vec<string> deps;
    Vec<string> feats;
}

func caseA() -> int {
    let mut nodes = vecNew<Node>();
    let mut fs = vecNew<string>();
    fs = push<string>(fs, "extra");
    nodes = push<Node>(nodes, Node { name: "root", deps: vecNew<string>(), feats: fs });
    let nd = get<Node>(nodes, 0);
    let mut ds = vecNew<string>();
    ds = push<string>(ds, "left");
    set<Node>(nodes, 0, Node { name: nd.name, deps: ds, feats: nd.feats });
    let nd2 = get<Node>(nodes, 0);
    if (get<string>(nd2.feats, 0) != "extra") { return 1; }
    if (get<string>(nd2.deps, 0) != "left") { return 1; }
    if (nd2.name != "root") { return 1; }
    return 0;
}

func caseB() -> int {
    let mut list = vecNew<Node>();
    let mut f0 = vecNew<string>(); f0 = push<string>(f0, "z_feat");
    let mut f1 = vecNew<string>(); f1 = push<string>(f1, "a_feat");
    list = push<Node>(list, Node { name: "z", deps: vecNew<string>(), feats: f0 });
    list = push<Node>(list, Node { name: "a", deps: vecNew<string>(), feats: f1 });
    let key = get<Node>(list, 1);
    set<Node>(list, 1, get<Node>(list, 0));
    set<Node>(list, 0, key);
    if (get<string>(get<Node>(list, 0).feats, 0) != "a_feat") { return 1; }
    if (get<string>(get<Node>(list, 1).feats, 0) != "z_feat") { return 1; }
    return 0;
}

// a read-only scan over a parameter: borrowed, no copy
func totalFeats(nodes: Vec<Node>) -> int {
    let mut total = 0;
    let mut i = 0;
    while (i < veclen<Node>(nodes)) {
        let n = get<Node>(nodes, i);
        total = total + veclen<string>(n.feats);
        i = i + 1;
    }
    return total;
}

func main() -> int {
    let mut bad = 0;
    let mut round = 0;
    let mut b0 = 0;
    while (round < 2) {
        b0 = activeAllocations();
        let mut i = 0;
        while (i < 1000) {
            bad = bad + caseA() + caseB();
            i = i + 1;
        }
        round = round + 1;
    }
    let delta = activeAllocations() - b0;
    let mut all = vecNew<Node>();
    let mut f = vecNew<string>(); f = push<string>(f, "x"); f = push<string>(f, "y");
    all = push<Node>(all, Node { name: "n", deps: vecNew<string>(), feats: f });
    if (totalFeats(all) != 2) { bad = bad + 1; }
    outln("bad " + intstr(bad));
    if (delta != 0) { outln("leak"); return 1; }
    return 0;
}
"#;
    run_test_stage3_both_backends("vec_of_owning_structs_no_leak", src, "bad 0\n", 0);
}

#[test]
fn test_81_slot_struct_reads_in_arena_functions_stay_views() {
    // arenaReset reclaims everything allocated since its mark: a function managing an arena keeps reading a
    // slot struct element after a reset, so the read must not be a copy made after the mark (B7)
    let src = r#"
module main;
><salivo.std.core::{outln};
><salivo.std.convert::{intstr};
><salivo.std.mem::{arenaMark, arenaReset};
><salivo.std.collections::{Vec, vecNew, push, get, veclen};

struct Node {
    string name;
    Vec<string> deps;
    Vec<string> feats;
}

func scan() -> int {
    let mut items = vecNew<Node>();
    let mut k = 0;
    while (k < 50) {
        let mut fs = vecNew<string>();
        fs = push<string>(fs, "f" + intstr(k));
        items = push<Node>(items, Node { name: "n" + intstr(k), deps: vecNew<string>(), feats: fs });
        k = k + 1;
    }
    let mut bad = 0;
    let mut i = 0;
    let mut m = arenaMark();
    while (i < veclen<Node>(items)) {
        let n = get<Node>(items, i);
        let junk = "junk" + intstr(i);
        arenaReset(m);
        m = arenaMark();
        let churn = "yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy" + intstr(i);
        let churn2 = "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz" + intstr(i);
        if (n.name != "n" + intstr(i)) { bad = bad + 1; }
        if (get<string>(n.feats, 0) != "f" + intstr(i)) { bad = bad + 1; }
        if (len(churn) + len(churn2) < 0) { bad = bad + 1; }
        i = i + 1;
    }
    arenaReset(m);
    return bad;
}

func main() -> int {
    outln("bad " + intstr(scan()));
    return 0;
}
"#;
    run_test_stage3_both_backends("arena_slot_struct_reads", src, "bad 0\n", 0);
}

#[test]
fn test_82_read_only_get_of_slot_struct_borrows_instead_of_copying() {
    // `let f = get<Fn>(functions, i); f.name` only reads, so the binding borrows the slot struct: its own
    // drop glue is not a use of a deep copy. A deep copy per iteration (`__salivo_nclone_Fn`, a Vec field
    // makes Fn a slot struct) was quadratic in the compiler's own lookups (B7)
    let src = r#"
module main;
><salivo.std.core::{outln};
><salivo.std.collections::{Vec, vecNew, push, get, veclen};

struct Fn { name: string, insts: Vec<string> }

func findIdx(functions: Vec<Fn>, name: string) -> int {
    let n = veclen<Fn>(functions);
    let mut i = 0;
    while (i < n) {
        let f = get<Fn>(functions, i);
        if (f.name == name) { return i; }
        i = i + 1;
    }
    return -1;
}

func main() -> int {
    let mut v = vecNew<Fn>();
    v = push<Fn>(v, Fn { name: "a", insts: vecNew<string>() });
    v = push<Fn>(v, Fn { name: "b", insts: vecNew<string>() });
    outln($"{findIdx(v, "b")}");
    outln($"{findIdx(v, "zz")}");
    return 0;
}
"#;
    run_test_stage3_both_backends("borrowed_slot_struct_get", src, "1\n-1\n", 0);

    // the emitted LLVM IR of findIdx must not call a deep-copy helper: run the Stage 3 compiler directly,
    // it leaves `<output>.ll` next to the output
    let compiler = stage3_compiler::ensure();
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    let dir = std::env::temp_dir().join(format!(
        "salivo_test_dir_{}_borrowed_ll",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    let source_file = dir.join("probe.sal");
    let out = dir.join("probe.exe");
    fs::write(&source_file, src).unwrap();
    let output = Command::new(&compiler)
        .env("SALIVO_SOURCE_FILE", &source_file)
        .env("SALIVO_BOOTSTRAP_OUTPUT", &out)
        .env("SALIVO_STAGE3_DIR", repo.join("compiler").join("stage3"))
        .env("SALIVO_STD_DIR", repo.join("std"))
        .output()
        .expect("failed to run the Stage 3 compiler");
    let ll = fs::read_to_string(dir.join("probe.exe.ll")).unwrap_or_else(|_| {
        panic!(
            "no .ll emitted\nSTDOUT: {}\nSTDERR: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    let _ = fs::remove_dir_all(&dir);
    let start = ll
        .find("define i64 @findIdx(")
        .expect("findIdx not in the .ll");
    let body = &ll[start..];
    let body = &body[..body.find("\n}").expect("findIdx body unterminated")];
    assert!(
        !body.contains("__salivo_nclone_"),
        "findIdx deep-copies the slot struct it only reads:\n{}",
        body
    );
}

/// `sf build --deny CATS` of a program (Kiln enforces the policy at link time): whether it built, and the output
fn build_denying(name: &str, source: &str, deny: &str) -> (bool, String) {
    let dir = std::env::temp_dir().join(format!(
        "salivo_test_dir_{}_{}_{}",
        std::process::id(),
        name,
        deny.replace(',', "_")
    ));
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join(format!("{}.sal", name));
    fs::write(&file, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_sf"))
        .env("PATH", llvm_path())
        .arg("build")
        .arg(&file)
        .args(["--deny", deny])
        .current_dir(&dir)
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(&dir);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.success(), text)
}

/// The runtime's crash handling reads SALIVO_BACKTRACE, loads dbghelp.dll, opens the running executable (panic
/// backtraces) and ends the process (stack overflow). None of it is the program's doing, so a program that only
/// prints or panics builds under every policy.
#[test]
#[cfg(windows)]
fn test_deny_accepts_programs_without_the_capability() {
    let prints = r#"module main;
><salivo.std.core::{outln};
func main() -> int { outln("hi"); return 0; }
"#;
    let panics = r#"module main;
><salivo.std.core::{outln, panic};
func deep(n: int) -> int { if (n == 0) { panic("boom"); } return deep(n - 1) + 1; }
func main() -> int { outln("start"); return deep(3); }
"#;
    for (name, source) in [("deny_prints", prints), ("deny_panics", panics)] {
        for deny in [
            "fs",
            "process",
            "env",
            "dynload",
            "net,fs,process,env,dynload",
        ] {
            let (built, text) = build_denying(name, source, deny);
            assert!(
                built,
                "{} was refused under --deny {}:\n{}",
                name, deny, text
            );
        }
    }
}

/// A program's own use of a denied capability is refused with its call chain, also when it is the very import the
/// runtime's crash handling uses (_wfopen, TerminateProcess, GetProcAddress) or comes from a function with the runtime's name.
#[test]
#[cfg(windows)]
fn test_deny_refuses_programs_with_the_capability() {
    let cases = [
        (
            "deny_reads_file",
            r#"module main;
><salivo.std.core::{outln};
><salivo.std.io::{readStr};
func load() -> int { let r = readStr("x.txt"); if (r.is_ok) { outln(r.value); } return 0; }
func main() -> int { return load(); }
"#,
            "fs",
            "_wfopen",
        ),
        (
            "deny_opens_file",
            r#"module main;
><salivo.std.core::{outln};
><salivo.std.fs::{open};
func main() -> int { let h = open("y.txt", "w"); outln("done"); return 0; }
"#,
            "fs",
            "_wfopen",
        ),
        (
            "deny_same_name",
            r#"module main;
><salivo.std.core::{outln};
><salivo.std.io::{readStr};
func shim_open_self() -> int { let r = readStr("x.txt"); if (r.is_ok) { return 1; } return 0; }
func main() -> int { let r = shim_open_self(); outln("done"); return r; }
"#,
            "fs",
            "_wfopen",
        ),
        (
            "deny_starts_process",
            r#"module main;
><salivo.std.core::{outln};
><salivo.std.process::{exec};
><salivo.std.collections::{Vec, vecNew, push};
func main() -> int {
    let mut a = vecNew<string>();
    a = push<string>(a, "cmd");
    let r = exec(a);
    outln("done");
    return 0;
}
"#,
            "process",
            "CreateProcessW",
        ),
        (
            "deny_ends_process",
            r#"module main;
><salivo.std.core::{outln};
><salivo.std.process::{childKill};
func main() -> int { let r = childKill(1); outln("done"); return 0; }
"#,
            "process",
            "TerminateProcess",
        ),
        (
            "deny_reads_env",
            r#"module main;
><salivo.std.core::{outln};
func main() -> int { outln(env("PATH", "none")); return 0; }
"#,
            "env",
            "GetEnvironmentVariableW",
        ),
        (
            "deny_loads_code",
            r#"module main;
><salivo.std.core::{outln};
><salivo.std.desktop::{windowCreate};
func main() -> int { let w = windowCreate("t", 100, 100); outln("done"); return 0; }
"#,
            "dynload",
            "GetProcAddress",
        ),
        (
            "deny_makes_symlink",
            r#"module main;
><salivo.std.core::{outln};
><salivo.std.fs::{symlink};
func main() -> int { let r = symlink("a", "b"); outln("done"); return 0; }
"#,
            "fs",
            "CreateSymbolicLinkW",
        ),
    ];
    for (name, source, category, import) in cases {
        for deny in [category, "net,fs,process,env,dynload"] {
            let (built, text) = build_denying(name, source, deny);
            assert!(!built, "{} built under --deny {}", name, deny);
            let grant = format!("denied capability '{}': {} (", category, import);
            // the chain is the program's, not the runtime's crash handling
            let line = text
                .lines()
                .find(|l| l.contains(&grant))
                .unwrap_or_else(|| {
                    panic!(
                        "{} under --deny {}: no \"{}\" in:\n{}",
                        name, deny, grant, text
                    )
                });
            assert!(line.contains("reached via main -> "), "{}", line);
            assert!(!line.contains("salivo_panic_trace"), "{}", line);
            assert!(!line.contains("salivo_fatal_init"), "{}", line);
        }
    }
}

#[test]
fn test_83_kiln_builds_at_the_same_time() {
    // On Linux and macOS all compilers wrote the machine's name to one file, and each deleted it after reading: of
    // several builds at once, some reported the platform as unsupported
    let builds: Vec<_> = (0..8)
        .map(|i| {
            std::thread::spawn(move || {
                run_test_with(
                    &format!("kiln_at_the_same_time_{}", i),
                    "module main;\n><salivo.std.core::{outln};\nfunc main() -> int { outln(\"built\"); return 0; }\n",
                    "built\n",
                    0,
                    false,
                    Some("kiln"),
                )
            })
        })
        .collect();
    let failed = builds.into_iter().filter_map(|b| b.join().err()).count();
    assert_eq!(failed, 0, "builds that failed");
}
