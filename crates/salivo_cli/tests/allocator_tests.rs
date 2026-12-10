// SPDX-License-Identifier: FSL-1.1-ALv2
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

fn run_test(test_name: &str, source: &str, expected_stdout: &str, expected_exit_code: i32) {
    let test_dir = std::env::temp_dir().join(format!(
        "salivo_alloc_test_dir_{}_{}",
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
        .arg("run")
        .arg(&test_file)
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let exit_code = output.status.code().unwrap_or(-1);

    assert_eq!(
        exit_code, expected_exit_code,
        "Exit code mismatch on {}\nSTDOUT: {}\nSTDERR: {}",
        test_name, stdout, stderr
    );

    assert!(
        stdout.contains(expected_stdout.trim()),
        "Stdout mismatch on {}\nEXPECTED: {}\nGOT STDOUT: {}\nSTDERR: {}",
        test_name,
        expected_stdout,
        stdout,
        stderr
    );
}

#[test]
fn test_allocator_1_two_independent_allocations() {
    let source = r#"
module main;
><salivo.std.mem;

func main() -> int {
    let ptr1 = mem.allocate(16, 8);
    let ptr2 = mem.allocate(16, 8);
    if (ptr1 == 0 || ptr2 == 0) { return 1; }
    if (ptr1 == ptr2) { return 2; }
    mem.writei64(ptr1, 0, 111111);
    mem.writei64(ptr2, 0, 222222);
    let v1 = mem.readi64(ptr1, 0);
    let v2 = mem.readi64(ptr2, 0);
    mem.deallocate(ptr1, 16, 8);
    mem.deallocate(ptr2, 16, 8);
    if (v1 == 111111 && v2 == 222222) {
        outln("alloc_test1_ok");
        return 0;
    }
    return 3;
}
"#;
    run_test("alloc_1_independent", source, "alloc_test1_ok\n", 0);
}

#[test]
fn test_allocator_2_write_readbytes() {
    let source = r#"
module main;
><salivo.std.mem;

func main() -> int {
    let ptr = mem.allocate(64, 8);
    if (ptr == 0) { return 1; }
    let mut i = 0;
    while (i < 64) {
        mem.writebyte(ptr, i, (i + 10) % 256);
        i = i + 1;
    }
    let mut j = 0;
    while (j < 64) {
        let b = mem.readbyte(ptr, j);
        let expected = (j + 10) % 256;
        if (b != expected) { return 2; }
        j = j + 1;
    }
    mem.deallocate(ptr, 64, 8);
    outln("alloc_test2_ok");
    return 0;
}
"#;
    run_test("alloc_2_write_read", source, "alloc_test2_ok\n", 0);
}

#[test]
fn test_allocator_3_deallocate() {
    let source = r#"
module main;
><salivo.std.mem;

func main() -> int {
    let ptr = mem.allocate(32, 8);
    if (ptr == 0) { return 1; }
    mem.writei64(ptr, 0, 9999);
    let v = mem.readi64(ptr, 0);
    if (v != 9999) { return 2; }
    mem.deallocate(ptr, 32, 8);
    outln("alloc_test3_ok");
    return 0;
}
"#;
    run_test("alloc_3_deallocate", source, "alloc_test3_ok\n", 0);
}

#[test]
fn test_allocator_4_reallocate_expand() {
    let source = r#"
module main;
><salivo.std.mem;

func main() -> int {
    let ptr = mem.allocate(16, 8);
    if (ptr == 0) { return 1; }
    mem.writebyte(ptr, 0, 65);
    mem.writebyte(ptr, 1, 66);
    mem.writebyte(ptr, 2, 67);
    mem.writebyte(ptr, 3, 68);

    let new_ptr = mem.reallocate(ptr, 16, 64, 8);
    if (new_ptr == 0) { return 2; }

    let b0 = mem.readbyte(new_ptr, 0);
    let b1 = mem.readbyte(new_ptr, 1);
    let b2 = mem.readbyte(new_ptr, 2);
    let b3 = mem.readbyte(new_ptr, 3);
    if (b0 != 65 || b1 != 66 || b2 != 67 || b3 != 68) { return 3; }

    mem.writebyte(new_ptr, 30, 99);
    let b30 = mem.readbyte(new_ptr, 30);
    if (b30 != 99) { return 4; }

    mem.deallocate(new_ptr, 64, 8);
    outln("alloc_test4_ok");
    return 0;
}
"#;
    run_test("alloc_4_realloc_expand", source, "alloc_test4_ok\n", 0);
}

#[test]
fn test_allocator_5_shrink() {
    let source = r#"
module main;
><salivo.std.mem;

func main() -> int {
    let ptr = mem.allocate(64, 8);
    if (ptr == 0) { return 1; }
    mem.writebyte(ptr, 0, 77);
    mem.writebyte(ptr, 1, 88);

    let new_ptr = mem.reallocate(ptr, 64, 16, 8);
    if (new_ptr == 0) { return 2; }
    let b0 = mem.readbyte(new_ptr, 0);
    let b1 = mem.readbyte(new_ptr, 1);
    if (b0 != 77 || b1 != 88) { return 3; }

    mem.deallocate(new_ptr, 16, 8);
    outln("alloc_test5_ok");
    return 0;
}
"#;
    run_test("alloc_5_shrink", source, "alloc_test5_ok\n", 0);
}

#[test]
fn test_allocator_6_alignment() {
    let source = r#"
module main;
><salivo.std.mem;

func main() -> int {
    let p1 = mem.allocate(10, 1);
    let p2 = mem.allocate(10, 2);
    let p4 = mem.allocate(10, 4);
    let p8 = mem.allocate(10, 8);
    let p16 = mem.allocate(10, 16);
    let p32 = mem.allocate(10, 32);
    let p64 = mem.allocate(10, 64);

    if (p1 % 1 != 0) { return 1; }
    if (p2 % 2 != 0) { return 2; }
    if (p4 % 4 != 0) { return 4; }
    if (p8 % 8 != 0) { return 8; }
    if (p16 % 16 != 0) { return 16; }
    if (p32 % 32 != 0) { return 32; }
    if (p64 % 64 != 0) { return 64; }

    mem.deallocate(p1, 10, 1);
    mem.deallocate(p2, 10, 2);
    mem.deallocate(p4, 10, 4);
    mem.deallocate(p8, 10, 8);
    mem.deallocate(p16, 10, 16);
    mem.deallocate(p32, 10, 32);
    mem.deallocate(p64, 10, 64);

    outln("alloc_test6_ok");
    return 0;
}
"#;
    run_test("alloc_6_alignment", source, "alloc_test6_ok\n", 0);
}

#[test]
fn test_allocator_7_multiple_allocations() {
    let source = r#"
module main;
><salivo.std.mem;

func main() -> int {
    let mut i = 0;
    while (i < 100) {
        let size = (i + 1) * 8;
        let ptr = mem.allocate(size, 8);
        if (ptr == 0) { return 1; }
        mem.writei64(ptr, 0, i * 7);
        let val = mem.readi64(ptr, 0);
        if (val != i * 7) { return 2; }
        mem.deallocate(ptr, size, 8);
        i = i + 1;
    }
    outln("alloc_test7_ok");
    return 0;
}
"#;
    run_test("alloc_7_multiple", source, "alloc_test7_ok\n", 0);
}

#[test]
fn test_allocator_8_out_of_memory() {
    let source = r#"
module main;
><salivo.std.mem;

func main() -> int {
    let huge_size = 9000000000000000000;
    let ptr = mem.allocate(huge_size, 8);
    if (ptr == 0) {
        outln("alloc_test8_ok");
        return 0;
    }
    return 1;
}
"#;
    run_test("alloc_8_oom", source, "alloc_test8_ok\n", 0);
}
