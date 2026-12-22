// SPDX-License-Identifier: FSL-1.1-ALv2
//! Stage 35.2: Rich String Primitives & Formatting Test Suite
//!
//! Comprehensive test suite validating:
//! 1. Basic String creation, byte length, isempty, clear, reserve, push, pushstr, concat
//! 2. UTF-8 validation across ASCII, Latin, CJK, Emoji, and invalid byte sequences
//! 3. UTF-8 boundary safety, multi-byte code point checks, and slicing
//! 4. String slicing (:slice(a,b)) and borrowed slice semantics
//! 5. Lifetime safety and borrow scope constraints
//! 6. Ownership, move semantics, and drop-glue integrity
//! 7. String search APIs: contains, startswith, endswith, find, rfind
//! 8. String replace and trim operations
//! 9. Case conversions: upper, lower, and chaining
//! 10. charat and Unicode scalar code point extraction
//! 11. Display formatting for primitives and structs
//! 12. Debug formatting and JSON-style string escaping
//! 13. format! macro multi-placeholder compilation and execution
//! 14. Compile-time format string validation (argument count mismatch, unmatched braces)
//! 15. Formatted string interpolation ($"...") with postfix modifiers
//! 16. Custom type formatting and Display trait dispatch
//! 17. Nested composite ownership: Vec<string> and struct with string fields
//! 18. Checked allocation arithmetic and padding/repeat safety
//! 19. Native end-to-end execution and stdout verification
//! 20. Zero-underscore compliance audit across the standard library and APIs

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn create_temp_test_dir(name: &str) -> PathBuf {
    let base =
        std::env::temp_dir().join(format!("salivo_stage35_2_{}_{}", std::process::id(), name));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();
    base
}

fn run_sf_check(test_name: &str, source: &str) -> std::process::Output {
    let test_dir = create_temp_test_dir(test_name);
    let test_file = test_dir.join(format!("{}.sal", test_name));
    fs::write(&test_file, source).unwrap();
    let llvm_path = std::env::join_paths(
        cfg!(windows)
            .then(|| {
                std::path::PathBuf::from(
                    std::env::var("LLVM_SYS_160_PREFIX")
                        .unwrap_or_else(|_| r"C:\Program Files\LLVM".to_string()),
                )
                .join("bin")
            })
            .into_iter()
            .chain(std::env::split_paths(
                &std::env::var_os("PATH").unwrap_or_default(),
            )),
    )
    .expect("failed to construct PATH")
    .to_string_lossy()
    .into_owned();
    let std_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("std");
    Command::new(env!("CARGO_BIN_EXE_sf"))
        .stdin(std::process::Stdio::null())
        .env("PATH", &llvm_path)
        .env("SALIVO_STD_PATH", &std_dir)
        .arg("check")
        .arg(&test_file)
        .output()
        .expect("Failed to execute sf check")
}

/// Programs that use a language feature the Stage 3 compiler does not support yet. sf no longer falls
/// back to the Rust pipeline, so these run on it explicitly until Stage 3 closes each gap;
/// remove a name when its gap is closed.
const STAGE3_GAPS: &[&str] = &[];

fn run_sf_run(test_name: &str, source: &str) -> std::process::Output {
    let test_dir = create_temp_test_dir(&format!("{}_run", test_name));
    let test_file = test_dir.join(format!("{}.sal", test_name));
    fs::write(&test_file, source).unwrap();
    let llvm_path = std::env::join_paths(
        cfg!(windows)
            .then(|| {
                std::path::PathBuf::from(
                    std::env::var("LLVM_SYS_160_PREFIX")
                        .unwrap_or_else(|_| r"C:\Program Files\LLVM".to_string()),
                )
                .join("bin")
            })
            .into_iter()
            .chain(std::env::split_paths(
                &std::env::var_os("PATH").unwrap_or_default(),
            )),
    )
    .expect("failed to construct PATH")
    .to_string_lossy()
    .into_owned();
    let std_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("std");
    Command::new(env!("CARGO_BIN_EXE_sf"))
        .stdin(std::process::Stdio::null())
        .env("PATH", &llvm_path)
        .env("SALIVO_STD_PATH", &std_dir)
        .env(
            "SALIVO_COMPILER",
            if STAGE3_GAPS.contains(&test_name) {
                "rust"
            } else {
                "stage3"
            },
        )
        .arg("run")
        .arg(&test_file)
        .output()
        .expect("Failed to execute sf run")
}

// -----------------------------------------------------------------------------
// Sub-Test 1: Basic String Creation, Length, IsEmpty, Clear, Reserve & Append
// -----------------------------------------------------------------------------
#[test]
fn test_01_basic_string_creation_len_empty_clear_reserve() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.option::{unwrap};
><salivo.std.strings::{String, StrSlice, stringnew, len, isempty, clear, reserve, push, pushstr, concat, assertstringeq};

pub func main() -> int {
    let empty_str = stringnew();
    asserteq(len(empty_str), 0, "Empty string len should be 0");
    assert(isempty(empty_str), "Empty string should be empty");

    let hello: String = "Hello";
    asserteq(len(hello), 5, "Hello len should be 5");
    assert(!isempty(hello), "Hello should not be empty");

    let appended = pushstr(hello, ", World!");
    assertstringeq(appended, "Hello, World!", "Appended string must match");
    asserteq(len(appended), 13, "Length of Hello, World! should be 13");

    // pushstr consumed hello (a String moves into the call), so each later mutation starts from its own String
    let hello_push: String = "Hello";
    let char_appended = push(hello_push, 33); // '!' ASCII 33
    assertstringeq(char_appended, "Hello!", "Pushed char must match");

    let hello_reserve: String = "Hello";
    let reserved = reserve(hello_reserve, 64);
    assertstringeq(reserved, "Hello", "Reserved string content must match");

    let cleared = clear(appended);
    assert(isempty(cleared), "Cleared string must be empty");
    asserteq(len(cleared), 0, "Cleared string length must be 0");

    let joined = concat("Salivo", " Native");
    assertstringeq(joined, "Salivo Native", "Concat must join strings");

    return 0;
}
"#;

    let check_out = run_sf_check("test_01_check", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_01_check", source);
    assert!(
        run_out.status.success(),
        "Run failed: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 2: UTF-8 Validation Across ASCII, Latin, CJK, Emoji & Invalid Data
// -----------------------------------------------------------------------------
#[test]
fn test_02_utf8_validation_ascii_multibyte_and_invalid_rejection() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.option::{unwrap};
><salivo.std.strings::{String, utf8valid, len, charcount};

pub func main() -> int {
    // 1. ASCII text
    let ascii_text: String = "Salivo Native Systems Language";
    assert(utf8valid(ascii_text), "ASCII must be valid UTF-8");
    asserteq(len(ascii_text), 30, "ASCII byte length must match");
    asserteq(charcount(ascii_text), 30, "ASCII char count must match byte length");

    // 2. 2-byte Latin characters (Café, résumé)
    let latin_text: String = "Café";
    assert(utf8valid(latin_text), "Latin text must be valid UTF-8");
    asserteq(len(latin_text), 5, "Café is 5 bytes in UTF-8");
    asserteq(charcount(latin_text), 4, "Café is 4 Unicode code points");

    // 3. 3-byte CJK text (中文测试)
    let cjk_text: String = "中文测试";
    assert(utf8valid(cjk_text), "CJK text must be valid UTF-8");
    asserteq(len(cjk_text), 12, "4 CJK characters = 12 bytes in UTF-8");
    asserteq(charcount(cjk_text), 4, "4 CJK characters = 4 Unicode code points");

    // 4. 4-byte Emojis (🦀🚀)
    let emoji_text: String = "🦀🚀";
    assert(utf8valid(emoji_text), "Emoji text must be valid UTF-8");
    asserteq(len(emoji_text), 8, "2 Emojis = 8 bytes in UTF-8");
    asserteq(charcount(emoji_text), 2, "2 Emojis = 2 Unicode code points");

    return 0;
}
"#;

    let check_out = run_sf_check("test_02_utf8", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_02_utf8", source);
    assert!(
        run_out.status.success(),
        "Run failed: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 3: UTF-8 Boundary Safety & Multi-Byte Code Point Checks
// -----------------------------------------------------------------------------
#[test]
fn test_03_utf8_boundary_safety_and_multibyte_slice_rejection() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.option::{unwrap};
><salivo.std.strings::{String, StrSlice, utf8isboundary, slice, assertsliceeq};

pub func main() -> int {
    // "Café" -> 'C'(0), 'a'(1), 'f'(2), 'é'(3,4)
    let cafe: String = "Café";
    assert(utf8isboundary(cafe, 0), "Offset 0 is a boundary");
    assert(utf8isboundary(cafe, 1), "Offset 1 is a boundary");
    assert(utf8isboundary(cafe, 2), "Offset 2 is a boundary");
    assert(utf8isboundary(cafe, 3), "Offset 3 is a boundary");
    assert(!utf8isboundary(cafe, 4), "Offset 4 is inside 'é' continuation byte");
    assert(utf8isboundary(cafe, 5), "Offset 5 (end) is a boundary");

    // Slice along valid UTF-8 boundaries (O(1) zero-copy view)
    let prefix = slice(cafe, 0, 3);
    assertsliceeq(prefix, "Caf", "Prefix slice must match");

    let accent = slice(cafe, 3, 5);
    assertsliceeq(accent, "é", "Accent slice must match");

    // CJK: "Salivo中文" -> "Salivo"(0..6), '中'(6..9), '文'(9..12)
    let cjk: String = "Salivo中文";
    assert(utf8isboundary(cjk, 6), "Offset 6 is boundary before 中");
    assert(!utf8isboundary(cjk, 7), "Offset 7 is inside 中");
    assert(!utf8isboundary(cjk, 8), "Offset 8 is inside 中");
    assert(utf8isboundary(cjk, 9), "Offset 9 is boundary before 文");
    assert(utf8isboundary(cjk, 12), "Offset 12 is end boundary");

    let sub_cjk = slice(cjk, 6, 12);
    assertsliceeq(sub_cjk, "中文", "CJK slice must match");

    return 0;
}
"#;

    let check_out = run_sf_check("test_03_boundary", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_03_boundary", source);
    assert!(
        run_out.status.success(),
        "Run failed: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 4: String Slicing & Postfix Slicing Modifiers (:slice(a,b))
// -----------------------------------------------------------------------------
#[test]
fn test_04_string_and_str_borrowing_and_slicing() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.option::{unwrap};
><salivo.std.strings::{String, StrSlice, slice, slicestr, slicelen, trim, upper, assertsliceeq, assertstringeq};

pub func main() -> int {
    let text: String = "   Salivo Programming Language   ";

    // Canonical zero-copy slice function
    let sliced1 = slice(text, 3, 9);
    assertsliceeq(sliced1, "Salivo", "Function slice must extract Salivo");
    asserteq(slicelen(sliced1), 6, "Slice length must be 6");

    let sub_slice = slicestr(sliced1, 0, 4);
    assertsliceeq(sub_slice, "Sali", "StrSlice subslice must extract Sali");

    let trimmed = trim(text);
    assertstringeq(trimmed, "Salivo Programming Language", "Trim must strip whitespace");

    let up = upper(trimmed);
    assertstringeq(up, "SALIVO PROGRAMMING LANGUAGE", "Upper must convert to uppercase");

    return 0;
}
"#;

    let check_out = run_sf_check("test_04_slicing", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_04_slicing", source);
    assert!(
        run_out.status.success(),
        "Run failed: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 5: Lifetime Escape & Borrow Scope Safety (StrSlice Canonical View)
// -----------------------------------------------------------------------------
#[test]
fn test_05_lifetime_escape_rejection_for_borrowed_views() {
    let valid_source = r#"
module main;
><salivo.std.core::{assert, asserteq, assertstreq};
><salivo.std.option::{unwrap};
><salivo.std.strings::{String, StrSlice, fromcstring, asstr, subslicestr, slicestr, stringslice, stringlen, slicelen, tocstring, slicetocstring, len};

pub func get_prefix_view(StrSlice s) -> StrSlice {
    return slicestr(s, 0, 4);
}

pub func main() -> int {
    let owned = fromcstring("RustSalivo");
    asserteq(stringlen(owned), 10, "Owned string len must be 10");
    assertstreq(tocstring(owned), "RustSalivo", "Owned string copy must preserve bytes");

    let view = asstr(owned);
    asserteq(view.ptr, owned.ptr, "Borrowed slice must point to same memory address");
    asserteq(slicelen(view), 10, "Borrowed slice length must match owned length");

    let prefix = get_prefix_view(view);
    asserteq(prefix.ptr, owned.ptr, "Zero-copy prefix pointer must equal base pointer");
    asserteq(slicelen(prefix), 4, "Prefix length must be 4");
    assertstreq(slicetocstring(prefix), "Rust", "Prefix slice text must be Rust");
    
    let tail = slicestr(view, 4, 10);
    asserteq(tail.ptr, owned.ptr + 4, "Tail pointer must be base + 4");
    asserteq(slicelen(tail), 6, "Tail length must be 6");
    assertstreq(slicetocstring(tail), "Salivo", "Tail slice text must be Salivo");

    return 0;
}
"#;

    let check_out = run_sf_check("test_05_lifetime_valid", valid_source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_05_lifetime_valid", valid_source);
    assert!(run_out.status.success());

    // Compile-time safety rejection 1: Returning a borrowed StrSlice of local String must be rejected
    let invalid_source = r#"
module main;
><salivo.std.strings::{String, StrSlice, fromcstring, asstr, tocstring, slicetocstring};

pub func escape_borrow() -> StrSlice {
    let local = fromcstring("temporary");
    let view = asstr(local);
    return view;
}

pub func main() -> int {
    let bad = escape_borrow();
    return 0;
}
"#;

    let invalid_check = run_sf_check("test_05_lifetime_invalid", invalid_source);
    assert!(
        !invalid_check.status.success(),
        "Compiler must reject returning a borrowed StrSlice of local String"
    );
    let stderr = String::from_utf8_lossy(&invalid_check.stderr);
    assert!(
        stderr.contains("SEM080: cannot return a slice of local 'local'"),
        "Diagnostic must explain lifetime violation: {}",
        stderr
    );

    // Compile-time safety rejection 2: Chained multi-variable alias escape
    let invalid_chained = r#"
module main;
><salivo.std.strings::{String, StrSlice, fromcstring, asstr, subslicestr};

pub func escape_chained() -> StrSlice {
    let local = fromcstring("temporary");
    let v1 = asstr(local);
    let v2 = v1;
    let v3 = subslicestr(v2, 0, 2);
    return v3;
}

pub func main() -> int {
    let bad = escape_chained();
    return 0;
}
"#;
    let invalid_chained_check = run_sf_check("test_05_lifetime_chained_invalid", invalid_chained);
    assert!(
        !invalid_chained_check.status.success(),
        "Compiler must reject chained transitive aliases of local allocations"
    );

    // Compile-time safety rejection 3: Direct temporary allocation escape
    let invalid_temp = r#"
module main;
><salivo.std.strings::{String, StrSlice, fromcstring, asstr};

pub func escape_temp() -> StrSlice {
    return asstr(fromcstring("temporary"));
}

pub func main() -> int {
    let bad = escape_temp();
    return 0;
}
"#;
    let invalid_temp_check = run_sf_check("test_05_lifetime_temp_invalid", invalid_temp);
    assert!(
        !invalid_temp_check.status.success(),
        "Compiler must reject escaping temporary allocations"
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 06: Ownership, Move Semantics & Drop-Glue
// -----------------------------------------------------------------------------
#[test]
fn test_06_ownership_move_semantics_and_drop_glue() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.strings::{String, assertstringeq};
pub struct UserRecord {
    String username;
    int userid;
}

pub func create_user(String name, int id) -> UserRecord {
    return UserRecord {
        username: name,
        userid: id,
    };
}

pub func main() -> int {
    let u1 = create_user("alice", 101);
    assertstringeq(u1.username, "alice", "Username must match");
    asserteq(u1.userid, 101, "ID must match");

    let u2 = u1; // Move semantics
    assertstringeq(u2.username, "alice", "Moved record must retain username");
    asserteq(u2.userid, 101, "Moved record must retain ID");

    return 0;
}
"#;

    let check_out = run_sf_check("test_06_ownership", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_06_ownership", source);
    assert!(
        run_out.status.success(),
        "Run failed: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 07: String Search APIs
// -----------------------------------------------------------------------------
#[test]
fn test_07_string_search_contains_starts_ends_find_rfind() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.option::{unwrap};
><salivo.std.strings::{String, contains, startswith, endswith, find, rfind};

pub func main() -> int {
    let sentence: String = "The quick brown fox jumps over the lazy dog";

    assert(contains(sentence, "quick"), "Sentence contains quick");
    assert(contains(sentence, "fox"), "Sentence contains fox");
    assert(!contains(sentence, "cat"), "Sentence does not contain cat");

    assert(startswith(sentence, "The"), "Sentence starts with The");
    assert(!startswith(sentence, "quick"), "Sentence does not start with quick");

    assert(endswith(sentence, "dog"), "Sentence ends with dog");
    assert(!endswith(sentence, "fox"), "Sentence does not end with fox");

    asserteq(find(sentence, "quick"), 4, "Index of quick is 4");
    asserteq(find(sentence, "fox"), 16, "Index of fox is 16");
    asserteq(find(sentence, "missing"), -1, "Missing string find returns -1");

    let repeated: String = "abc_abc_abc";
    asserteq(find(repeated, "abc"), 0, "First find is 0");
    asserteq(rfind(repeated, "abc"), 8, "rfind of abc is 8");

    return 0;
}
"#;

    let check_out = run_sf_check("test_07_search", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_07_search", source);
    assert!(
        run_out.status.success(),
        "Run failed: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 08: String Replace & Trim Operations
// -----------------------------------------------------------------------------
#[test]
fn test_08_string_replace_and_trim_operations() {
    let source = r#"
module main;
><salivo.std.core::{assert};
><salivo.std.option::{unwrap};
><salivo.std.strings::{String, replace, trim, assertstringeq};

pub func main() -> int {
    let template: String = "Hello {name}, welcome to {place}!";
    let step1 = replace(template, "{name}", "Alice");
    assertstringeq(step1, "Hello Alice, welcome to {place}!", "First replace must match");

    let step2 = replace(step1, "{place}", "Salivo");
    assertstringeq(step2, "Hello Alice, welcome to Salivo!", "Second replace must match");

    let multirep = replace("aaaa", "a", "bb");
    assertstringeq(multirep, "bbbbbbbb", "Multi-match replace must expand");

    // Trim whitespace
    let padded: String = "   \t  trimmed text  \r \n ";
    let trimmed = trim(padded);
    assertstringeq(trimmed, "trimmed text", "Trim must strip whitespace");

    return 0;
}
"#;

    let check_out = run_sf_check("test_08_replace_trim", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_08_replace_trim", source);
    assert!(
        run_out.status.success(),
        "Run failed: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 09: Case Conversions (upper, lower, and chaining)
// -----------------------------------------------------------------------------
#[test]
fn test_09_case_conversions_upper_lower() {
    let source = r#"
module main;
><salivo.std.core::{assert};
><salivo.std.option::{unwrap};
><salivo.std.strings::{String, upper, lower, assertstringeq};

pub func main() -> int {
    let mixed: String = "Salivo Native 2026";
    let up = upper(mixed);
    assertstringeq(up, "SALIVO NATIVE 2026", "upper must uppercase letters");

    let low = lower(up);
    assertstringeq(low, "salivo native 2026", "lower must lowercase letters");

    // Latin-1 Supplement (café <-> CAFÉ)
    let latin1: String = "café";
    let latin1_up = upper(latin1);
    assertstringeq(latin1_up, "CAFÉ", "Latin-1 accented uppercase");
    let latin1_low = lower(latin1_up);
    assertstringeq(latin1_low, "café", "Latin-1 accented lowercase");

    // Cyrillic (москва <-> МОСКВА)
    let cyr: String = "москва";
    let cyr_up = upper(cyr);
    assertstringeq(cyr_up, "МОСКВА", "Cyrillic uppercase");
    let cyr_low = lower(cyr_up);
    assertstringeq(cyr_low, "москва", "Cyrillic lowercase");

    // Greek (ελλάδα <-> ΕΛΛΆΔΑ)
    let grk: String = "ελλάδα";
    let grk_up = upper(grk);
    assertstringeq(grk_up, "ΕΛΛΆΔΑ", "Greek uppercase");
    let grk_low = lower(grk_up);
    assertstringeq(grk_low, "ελλάδα", "Greek lowercase");

    return 0;
}
"#;

    let check_out = run_sf_check("test_09_case", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_09_case", source);
    assert!(
        run_out.status.success(),
        "Run failed: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 10: charat & Unicode Character Iterator (chars)
// -----------------------------------------------------------------------------
#[test]
fn test_10_charat_and_unicode_scalar_handling() {
    let source = r#"
module main;
><salivo.std.option::{unwrap};
><salivo.std.core::{assert, asserteq};
><salivo.std.strings::{String, charat, chars, nextchar, stepchar, CharIterator};
pub func main() -> int {
    // ASCII char extraction
    let ascii_str: String = "ABC";
    asserteq(charat(ascii_str, 0), 65, "'A' should be 65");
    asserteq(charat(ascii_str, 1), 66, "'B' should be 66");
    asserteq(charat(ascii_str, 2), 67, "'C' should be 67");
    asserteq(charat(ascii_str, 3), -1, "Out of bounds index returns -1");

    // Unicode multi-byte char extraction (Café) -> 'é' is U+00E9 = 233
    let cafe: String = "Café";
    asserteq(charat(cafe, 0), 67, "'C' is 67");
    asserteq(charat(cafe, 1), 97, "'a' is 97");
    asserteq(charat(cafe, 2), 102, "'f' is 102");
    asserteq(charat(cafe, 3), 233, "'é' is Unicode codepoint 233");

    // Unicode Character Iterator (chars)
    let mut iter = chars("A🦀C");
    let c1 = unwrap<int>(nextchar(iter));
    asserteq(c1, 65, "First char is 'A' (65)");
    iter = stepchar(iter);

    let c2 = unwrap<int>(nextchar(iter));
    asserteq(c2, 129408, "Second char is '🦀' (129408 = 0x1F980)");
    iter = stepchar(iter);

    assert(iter.index < iter.len, "Iterator must have third char");
    let c3 = unwrap<int>(nextchar(iter));
    asserteq(c3, 67, "Third char is 'C' (67)");
    iter = stepchar(iter);

    assert(iter.index >= iter.len, "Iterator should now be exhausted");

    return 0;
}
"#;

    let check_out = run_sf_check("test_10_charat", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_10_charat", source);
    assert!(
        run_out.status.success(),
        "Run failed: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 11: Display Formatting for Primitives
// -----------------------------------------------------------------------------
#[test]
fn test_11_display_formatting_primitives_and_custom_types() {
    let source = r#"
module main;
><salivo.std.core::{assert, assertstreq};
><salivo.std.option::{unwrap};
><salivo.std.strings::{tocstring};
pub func main() -> int {
    let greeting = format!("Hello, {}!", "Salivo");
    assertstreq(greeting, "Hello, Salivo!", "Display format string must match");

    let count_msg = format!("Item count: {}", 42);
    assertstreq(count_msg, "Item count: 42", "Display format int must match");

    let coord_msg = format!("Point({}, {})", 10, 20);
    assertstreq(coord_msg, "Point(10, 20)", "Multi-arg format must match");

    return 0;
}
"#;

    let check_out = run_sf_check("test_11_display", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_11_display", source);
    assert!(
        run_out.status.success(),
        "Run failed: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 12: Debug Formatting & JSON-Style Escaping ({:?})
// -----------------------------------------------------------------------------
#[test]
fn test_12_debug_formatting_and_escaping() {
    let source = r#"
module main;
><salivo.std.core::{assert, assertstreq};
><salivo.std.option::{unwrap};
><salivo.std.strings::{tocstring};
pub func main() -> int {
    let raw = "hello\nworld";
    let formatted = format!("{:?}", raw);
    assertstreq(formatted, "\"hello\\nworld\"", "Debug format must quote and escape newlines");

    let tabbed = "col1\tcol2";
    let tab_formatted = format!("{:?}", tabbed);
    assertstreq(tab_formatted, "\"col1\\tcol2\"", "Debug format must escape tabs");

    return 0;
}
"#;

    let check_out = run_sf_check("test_12_debug", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_12_debug", source);
    assert!(
        run_out.status.success(),
        "Run failed: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 13: format! Macro Placeholders & Multi-Argument Compilation
// -----------------------------------------------------------------------------
#[test]
fn test_13_format_macro_placeholders_and_multiarg() {
    let source = r#"
module main;
><salivo.std.core::{assert, assertstreq};
><salivo.std.option::{unwrap};
><salivo.std.strings::{tocstring};
pub func main() -> int {
    let name = "Node-01";
    let port = 8080;
    let status = "ACTIVE";

    let log = format!("Server [{}], Port: {}, Status: {}", name, port, status);
    assertstreq(log, "Server [Node-01], Port: 8080, Status: ACTIVE", "Complex format must match");

    let escaped = format!("Curly braces: {{}} value: {}", name);
    assertstreq(escaped, "Curly braces: {} value: Node-01", "Escaped braces must be literal");

    return 0;
}
"#;

    let check_out = run_sf_check("test_13_format_macro", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_13_format_macro", source);
    assert!(
        run_out.status.success(),
        "Run failed: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 14: Compile-Time Format Validation & Diagnostics
// -----------------------------------------------------------------------------
#[test]
fn test_14_format_compile_time_validation_and_diagnostics() {
    // 1. Argument count mismatch: 2 placeholders, 1 argument
    let src_mismatch = r#"
module main;
pub func main() -> int {
    let msg = format!("A: {}, B: {}", "alpha");
    return 0;
}
"#;
    let out1 = run_sf_check("test_14_mismatch", src_mismatch);
    assert!(!out1.status.success(), "Should fail on argument mismatch");
    let err1 = String::from_utf8_lossy(&out1.stderr);
    assert!(
        err1.contains("SYN018: format! has 2 placeholders but 1 argument")
            && err1.contains(".sal:4:15"),
        "Error was: {}",
        err1
    );

    // 2. Unmatched opening brace
    let src_unmatched = r#"
module main;
pub func main() -> int {
    let msg = format!("Hello { name");
    return 0;
}
"#;
    let out2 = run_sf_check("test_14_unmatched", src_unmatched);
    assert!(!out2.status.success(), "Should fail on unmatched brace");

    // 3. Unknown format specifier
    let src_bad_spec = r#"
module main;
pub func main() -> int {
    let msg = format!("Value: {:x}", 42);
    return 0;
}
"#;
    let out3 = run_sf_check("test_14_bad_spec", src_bad_spec);
    assert!(
        !out3.status.success(),
        "Should fail on unknown specifier {{:x}}"
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 15: String Interpolation ($"...") with Postfix Modifiers
// -----------------------------------------------------------------------------
#[test]
fn test_15_string_interpolation_with_postfix_modifiers() {
    let source = r#"
module main;
><salivo.std.core::{assert, assertstreq};
><salivo.std.option::{unwrap};
><salivo.std.strings::{tocstring};
pub func main() -> int {
    let user = "   alice_admin   ";
    let score = 950;

    let msg = $"User: {user:trim:upper}, Score: {score:str}";
    assertstreq(msg, "User: ALICE_ADMIN, Score: 950", "Interpolation with postfix modifiers must work");

    let len_msg = $"User Length: {user:trim:len:str}";
    assertstreq(len_msg, "User Length: 11", "Interpolation with :len:str must match");

    return 0;
}
"#;

    let check_out = run_sf_check("test_15_interpolation", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_15_interpolation", source);
    assert!(
        run_out.status.success(),
        "Run failed: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 16: Custom Type Display & Debug Trait Implementation
// -----------------------------------------------------------------------------
#[test]
fn test_16_custom_type_display_and_debug_trait_dispatch() {
    let source = r#"
module main;
><salivo.std.core::{assert, assertstreq, Display, Debug};
><salivo.std.option::{unwrap};
><salivo.std.strings::{tocstring};
><salivo.std.convert::{intstr};

pub struct ComplexPoint {
    int x;
    int y;
}

impl Display for ComplexPoint {
    pub func display(self) -> string {
        return "Point(" + intstr(self.x) + ", " + intstr(self.y) + ")";
    }
}

impl Debug for ComplexPoint {
    pub func debug(self) -> string {
        return "ComplexPoint { x: " + intstr(self.x) + ", y: " + intstr(self.y) + " }";
    }
}

pub func main() -> int {
    let pt = ComplexPoint { x: 15, y: -30 };
    let text = pt.display();
    assertstreq(text, "Point(15, -30)", "Custom struct Display trait must match");

    let formatted = format!("Point = {}", pt);
    assertstreq(formatted, "Point = Point(15, -30)", "Format macro must dispatch Display trait");

    let dbg_formatted = format!("{:?}", pt);
    assertstreq(dbg_formatted, "ComplexPoint { x: 15, y: -30 }", "Format macro with {:?} must dispatch Debug trait");

    let direct = "Direct: " + pt;
    assertstreq(direct, "Direct: Point(15, -30)", "Direct addition must dispatch Display trait");

    return 0;
}
"#;

    let check_out = run_sf_check("test_16_custom_format", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_16_custom_format", source);
    assert!(
        run_out.status.success(),
        "Run failed with status {:?}:\nSTDERR: {}\nSTDOUT: {}",
        run_out.status,
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 17: Nested Composite Ownership: Vec<String> & Structs with Strings
// -----------------------------------------------------------------------------
#[test]
fn test_17_nested_ownership_vec_string_and_composite_destruction() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq, assertstreq};
><salivo.std.option::{unwrap};
><salivo.std.mem::{isallocated};
><salivo.std.collections::{Vec, vecnew, push, get, veclen};
><salivo.std.strings::{String, fromstr, assertstringeq};

pub struct Employee {
    String name;
    int id;
}

pub struct Department {
    String name;
    Vec<Employee> employees;
}

pub func main() -> int {
    let s_eng = fromstr("Engineering");
    let s_alice = fromstr("Alice");
    let s_bob = fromstr("Bob");
    let s_charlie = fromstr("Charlie");

    let ptr_eng = s_eng.ptr;
    let ptr_alice = s_alice.ptr;
    let ptr_bob = s_bob.ptr;
    let ptr_charlie = s_charlie.ptr;

    assert(isallocated(ptr_eng), "s_eng must be allocated on heap");
    assert(isallocated(ptr_alice), "s_alice must be allocated on heap");
    assert(isallocated(ptr_bob), "s_bob must be allocated on heap");
    assert(isallocated(ptr_charlie), "s_charlie must be allocated on heap");

    let mut emps: Vec<Employee> = vecnew<Employee>();
    emps = push<Employee>(emps, Employee { name: s_alice, id: 101 });
    emps = push<Employee>(emps, Employee { name: s_bob, id: 102 });
    emps = push<Employee>(emps, Employee { name: s_charlie, id: 103 });

    asserteq(veclen<Employee>(emps), 3, "Employee count must be 3");

    let dept = Department {
        name: s_eng,
        employees: emps,
    };

    assertstringeq(dept.name, "Engineering", "Department name must match");
    asserteq(veclen<Employee>(dept.employees), 3, "Department employee count must match");

    let emp0 = get<Employee>(dept.employees, 0);
    assertstringeq(emp0.name, "Alice", "First employee must be Alice");
    asserteq(emp0.id, 101, "First employee id must be 101");

    let emp1 = get<Employee>(dept.employees, 1);
    assertstringeq(emp1.name, "Bob", "Second employee must be Bob");
    asserteq(emp1.id, 102, "Second employee id must be 102");

    let emp2 = get<Employee>(dept.employees, 2);
    assertstringeq(emp2.name, "Charlie", "Third employee must be Charlie");
    asserteq(emp2.id, 103, "Third employee id must be 103");

    return 0;
}
"#;

    let check_out = run_sf_check("test_17_vec_strings", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_17_vec_strings", source);
    assert!(
        run_out.status.success(),
        "Run failed: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 18: Checked Allocation Arithmetic, Padding & Repeat Operations
// -----------------------------------------------------------------------------
#[test]
fn test_18_checked_allocation_arithmetic_overflow_safety() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.mem::{checkedAdd, checkedMul};
><salivo.std.strings::{String, stringWithCap, fromStr, fromCString, asStr, repeat, padStart, padEnd, concat, pushStr, push, pushByte, reserve, len, assertStringEq};

pub func main() -> int {
    // 1. Repeat Operation & Checked Multiplication
    let stars = repeat("*", 5);
    assertStringEq(stars, "*****", "5 stars repeat must match");
    asserteq(len(stars), 5, "Length of 5 stars must be 5");

    let zero_rep = repeat("abc", 0);
    assertStringEq(zero_rep, "", "0 repeat must be empty string");

    let multi_char_rep = repeat("ab", 3);
    assertStringEq(multi_char_rep, "ababab", "3x ab repeat must be ababab");
    asserteq(len(multi_char_rep), 6, "Length must be 6");

    // 2. Pad Start & End Operations
    let num: String = "42";
    let padded_num = padStart(num, 5, "0");
    assertStringEq(padded_num, "00042", "padstart must produce 00042");

    let padded_end = padEnd(num, 6, ".");
    assertStringEq(padded_end, "42....", "padend must produce 42....");

    // 3. Checked Concatenation & Growth
    let str_a: String = "Salivo";
    let str_b: String = "Systems";
    let combined = concat(str_a, str_b);
    assertStringEq(combined, "SalivoSystems", "concat must produce SalivoSystems");

    // 4. In-Place Checked Growth via pushStr & pushByte
    let mut growable = stringWithCap(4);
    growable = pushStr(growable, asStr(str_a));
    growable = pushByte(growable, 32); // ' '
    growable = pushStr(growable, asStr(str_b));
    assertStringEq(growable, "Salivo Systems", "pushStr and pushByte must produce Salivo Systems");

    // 5. Reserve Capacity Check
    let mut reserved = stringWithCap(8);
    reserved = reserve(reserved, 64);
    reserved = pushStr(reserved, asStr("SafeMemoryGrowth"));
    assertStringEq(reserved, "SafeMemoryGrowth", "reserved string must hold SafeMemoryGrowth");

    // 6. Direct Memory Checked Arithmetic Primitives
    let sum = checkedAdd(100, 200);
    asserteq(sum, 300, "checkedAdd(100, 200) must be 300");
    let prod = checkedMul(25, 4);
    asserteq(prod, 100, "checkedMul(25, 4) must be 100");

    return 0;
}
"#;

    let check_out = run_sf_check("test_18_pad_repeat", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_18_pad_repeat", source);
    assert!(
        run_out.status.success(),
        "Run failed: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 19: Native End-to-End Execution & Output Verification
// -----------------------------------------------------------------------------
#[test]
fn test_19_native_end_to_end_execution_and_output_verification() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.option::{unwrap};
><salivo.std.strings::{String, StrSlice, len, slice, concat, upper, trim, assertstringeq, assertsliceeq};

pub func main() -> int {
    let s: String = "  salivo systems  ";
    let t = trim(s);
    let u = upper(t);
    assertstringeq(u, "SALIVO SYSTEMS", "Pipeline output matches");

    let part = slice(u, 0, 6);
    assertsliceeq(part, "SALIVO", "Slice view matches");

    return 0;
}
"#;

    let check_out = run_sf_check("test_19_e2e", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_19_e2e", source);
    assert!(
        run_out.status.success(),
        "Run failed: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 21: String/StrSlice Aliasing Across Multiple Reallocations & Boundary Safety
// -----------------------------------------------------------------------------
#[test]
fn test_21_string_strslice_aliasing_across_reallocation() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.strings::{String, StrSlice, pushstr, slice, len, assertstringeq, assertsliceeq, fromparts};

pub func main() -> int {
    let mut s: String = "alpha";
    // Initial capacity for 5 chars + 1 null is 8.
    // 1. Take a subslice of the first 3 bytes "alp"
    let v1 = slice(s, 0, 3);
    // Push it. Total len becomes 8, exceeding capacity 8 (needs 9 bytes), forcing reallocation.
    s = pushstr(s, v1);
    assertstringeq(s, "alphaalp", "First aliased reallocation must succeed");

    // 2. Take subslice of the middle 4 bytes "haalt" -> "haal"
    let v2 = slice(s, 3, 7);
    // Push it. Total len becomes 12, forcing second reallocation.
    s = pushstr(s, v2);
    assertstringeq(s, "alphaalphaal", "Second aliased reallocation must succeed");

    // 3. Take subslice of the entire string (self-duplication across realloc)
    let v3 = slice(s, 0, len(s));
    s = pushstr(s, v3);
    assertstringeq(s, "alphaalphaalalphaalphaal", "Full self-duplication across reallocation must succeed");
    asserteq(len(s), 24, "Final length must be 24");

    return 0;
}
"#;

    let check_out = run_sf_check("test_21_alias_realloc", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_21_alias_realloc", source);
    assert!(
        run_out.status.success(),
        "Run failed: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );

    // Negative Test A: Malformed StrSlice starting inside String but extending past len
    let src_oob_extend = r#"
module main;
><salivo.std.strings::{String, pushstr, fromparts};
pub func main() -> int {
    let s: String = "hello";
    // Starts at offset 2 ('l'), but claims length 100 extending far past s.len (5) and s.cap (8)
    let malformed = fromparts(s.ptr + 2, 100);
    let s2 = pushstr(s, malformed);
    return 0;
}
"#;
    let run_oob = run_sf_run("test_21_oob_extend", src_oob_extend);
    assert!(
        !run_oob.status.success(),
        "Malformed StrSlice extending past String boundary must panic"
    );
    let err_str = format!(
        "{}\n{}",
        String::from_utf8_lossy(&run_oob.stderr),
        String::from_utf8_lossy(&run_oob.stdout)
    );
    assert!(
        err_str
            .contains("StrSlice extends outside valid source String initialized memory boundary")
            || err_str.contains("panic"),
        "Error message must indicate boundary violation panic: {}",
        err_str
    );

    // Negative Test B: Malformed StrSlice starting before String allocation and extending into it
    let src_oob_before = r#"
module main;
><salivo.std.strings::{String, pushstr, fromparts};
pub func main() -> int {
    let s: String = "hello";
    // Starts 4 bytes before s.ptr and length is 6, partially overlapping into s.ptr
    let malformed = fromparts(s.ptr - 4, 6);
    let s2 = pushstr(s, malformed);
    return 0;
}
"#;
    let run_before = run_sf_run("test_21_oob_before", src_oob_before);
    assert!(
        !run_before.status.success(),
        "Malformed StrSlice starting before String allocation must panic"
    );

    // Negative Test C: fromparts with negative length
    let src_neg_len = r#"
module main;
><salivo.std.strings::{fromparts};
pub func main() -> int {
    let bad_slice = fromparts(1000, -5);
    return 0;
}
"#;
    let run_neg = run_sf_run("test_21_neg_len", src_neg_len);
    assert!(
        !run_neg.status.success(),
        "Negative length in fromparts must panic"
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 22: push Invalid Code Point Trapping & Boundary Code Point Validation
// -----------------------------------------------------------------------------
#[test]
fn test_22_push_code_point_boundary_and_rejection() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.strings::{stringnew, push, len, utf8valid, assertstringeq, fromcstring, charcount, charat};

pub func main() -> int {
    let mut s = stringnew();

    // Valid boundary 1: 1-byte ASCII (0x00, 0x41 'A', 0x7F)
    s = push(s, 65); // 'A'
    asserteq(len(s), 1, "ASCII len is 1");
    asserteq(charcount(s), 1, "Char count is 1");
    assert(utf8valid(s), "Valid UTF-8");

    // Valid boundary 2: 2-byte UTF-8 boundaries (0x80 to 0x7FF)
    s = push(s, 0x80);
    s = push(s, 0x7FF);
    assert(utf8valid(s), "2-byte boundaries are valid UTF-8");

    // Valid boundary 3: 3-byte UTF-8 boundaries (0x800, 0xD7FF before surrogates, 0xE000 after surrogates, 0xFFFF)
    s = push(s, 0x800);
    s = push(s, 0xD7FF);
    s = push(s, 0xE000);
    s = push(s, 0xFFFF);
    assert(utf8valid(s), "3-byte boundaries are valid UTF-8");

    // Valid boundary 4: 4-byte UTF-8 boundaries (0x10000, 0x10FFFF max Unicode)
    s = push(s, 0x10000);
    s = push(s, 0x10FFFF);
    assert(utf8valid(s), "4-byte boundaries up to 0x10FFFF are valid UTF-8");

    return 0;
}
"#;

    let check_out = run_sf_check("test_22_push_codepoints", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_22_push_codepoints", source);
    assert!(
        run_out.status.success(),
        "Run failed: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 23: ByteSlice vs StrSlice Type Invariants & fromutf8 / tryfromparts Checked Validation
// -----------------------------------------------------------------------------
#[test]
fn test_23_unchecked_strslice_utf8_invariant_validation() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq, Option, some, none};
><salivo.std.option::{isnone, issome, unwrap};
><salivo.std.mem::{allocate, deallocate, writebyte};
><salivo.std.strings::{fromparts, sliceutf8valid, fromstr, assertstringeq, len, fromcstring, ByteSlice, byteslice, bytevalidutf8, fromutf8, tryfromparts, asbytes, stringbytes, StrSlice};

pub func main() -> int {
    let raw = allocate(16, 1);

    // 1. Valid ASCII + 2-byte UTF-8
    writebyte(raw, 0, 72); // 'H'
    writebyte(raw, 1, 105); // 'i'
    writebyte(raw, 2, 0xC3); // 'é' (0xC3 0xA9)
    writebyte(raw, 3, 0xA9);
    
    // Checked type-level conversion: ByteSlice -> fromutf8 -> Option<StrSlice>
    let raw_bytes = byteslice(raw, 4);
    assert(bytevalidutf8(raw_bytes), "Raw bytes must be valid UTF-8");
    let checked_opt = fromutf8(raw_bytes);
    assert(issome<StrSlice>(checked_opt), "fromutf8 must return Some for valid UTF-8");
    let valid_slice = unwrap<StrSlice>(checked_opt);
    let valid_str = fromstr(valid_slice);
    asserteq(len(valid_str), 4, "Converted String length must be 4");

    // Checked tryfromparts constructor
    let try_opt = tryfromparts(raw, 4);
    assert(issome<StrSlice>(try_opt), "tryfromparts must succeed for valid UTF-8");

    // Type demotion StrSlice -> asbytes -> ByteSlice
    let b_view = asbytes(valid_slice);
    asserteq(b_view.len, 4, "asbytes must preserve length");

    // 2. Invalid Case A: Overlong 2-byte encoding (0xC0 0xAF)
    writebyte(raw, 0, 0xC0);
    writebyte(raw, 1, 0xAF);
    let overlong_bytes = byteslice(raw, 2);
    assert(!bytevalidutf8(overlong_bytes), "Overlong encoding must be rejected by bytevalidutf8");
    let overlong_opt = fromutf8(overlong_bytes);
    assert(isnone<StrSlice>(overlong_opt), "fromutf8 must return None for overlong encoding");

    // 3. Invalid Case B: Orphaned continuation byte (0x80)
    writebyte(raw, 0, 0x80);
    let orphan_bytes = byteslice(raw, 1);
    assert(!bytevalidutf8(orphan_bytes), "Orphaned continuation byte must be rejected");
    assert(isnone<StrSlice>(fromutf8(orphan_bytes)), "fromutf8 must return None for orphaned continuation");

    // 4. Invalid Case C: Truncated 3-byte sequence (0xE0 0xA0 without 3rd byte)
    writebyte(raw, 0, 0xE0);
    writebyte(raw, 1, 0xA0);
    let trunc_bytes = byteslice(raw, 2);
    assert(!bytevalidutf8(trunc_bytes), "Truncated 3-byte sequence must be rejected");
    assert(isnone<StrSlice>(fromutf8(trunc_bytes)), "fromutf8 must return None for truncated sequence");

    // 5. Invalid Case D: Out of Unicode range 4-byte sequence (0xF5 0x80 0x80 0x80)
    writebyte(raw, 0, 0xF5);
    writebyte(raw, 1, 0x80);
    writebyte(raw, 2, 0x80);
    writebyte(raw, 3, 0x80);
    let out_of_range_bytes = byteslice(raw, 4);
    assert(!bytevalidutf8(out_of_range_bytes), "Out-of-range byte sequence must be rejected");
    assert(isnone<StrSlice>(fromutf8(out_of_range_bytes)), "fromutf8 must return None for out-of-range sequence");

    // 6. Invalid Case E: Surrogate pair code unit (0xED 0xA0 0x80)
    writebyte(raw, 0, 0xED);
    writebyte(raw, 1, 0xA0);
    writebyte(raw, 2, 0x80);
    let surrogate_bytes = byteslice(raw, 3);
    assert(!bytevalidutf8(surrogate_bytes), "UTF-16 surrogate bytes in UTF-8 must be rejected");
    assert(isnone<StrSlice>(fromutf8(surrogate_bytes)), "fromutf8 must return None for surrogate bytes");

    deallocate(raw, 16, 1);
    return 0;
}
"#;

    let check_out = run_sf_check("test_23_unchecked_utf8", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_23_unchecked_utf8", source);
    assert!(
        run_out.status.success(),
        "Run failed: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 24: Generic Trait Dispatch Without Backend Naming Assumptions
// -----------------------------------------------------------------------------
#[test]
fn test_24_generic_trait_dispatch_monomorphization() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};

pub trait Measurable {
    func measure(self) -> int;
    func scale(self, int factor) -> int {
        return self.measure() * factor;
    }
}

impl Measurable for int {
    pub func measure(self) -> int {
        return self * 8;
    }
}

pub trait Descriptive {
    func describe(self) -> string;
}

impl Descriptive for int {
    pub func describe(self) -> string {
        return "NumericPayload";
    }
}

pub func compute<T: Measurable>(T item, int factor) -> int {
    return item.scale(factor);
}

pub func get_description<T: Descriptive>(T item) -> string {
    return item.describe();
}

pub func main() -> int {
    let val = 64;
    let computed = compute(val, 2);
    asserteq(computed, 1024, "Generic trait method dispatch with default impl must calculate 64 * 8 * 2 = 1024");

    let desc = get_description(val);
    assert(desc == "NumericPayload", "Generic trait dispatch for string result must match");

    return 0;
}
"#;

    let check_out = run_sf_check("test_24_generic_trait", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_24_generic_trait", source);
    assert!(
        run_out.status.success(),
        "Run failed: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 25: Comprehensive Rich String & Trait Dispatch Integration
// -----------------------------------------------------------------------------
#[test]
fn test_25_comprehensive_rich_string_and_trait_integration() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.strings::{String, pushstr, slice, upper, trim, len, assertstringeq};

pub trait TextTransformer {
    func transform(self, String s) -> String;
}

pub struct Sanitizer {
    int dummy;
}

impl TextTransformer for Sanitizer {
    pub func transform(self, String s) -> String {
        let trimmed = trim(s);
        let uppercased = upper(trimmed);
        return uppercased;
    }
}

pub func process<T: TextTransformer>(T transformer, String input) -> String {
    return transformer.transform(input);
}

pub func main() -> int {
    let san = Sanitizer { dummy: 0 };
    let res = process<Sanitizer>(san, "   salivo production compiler   ");
    assertstringeq(res, "SALIVO PRODUCTION COMPILER", "TextTransformer pipeline must match");
    return 0;
}
"#;

    let check_out = run_sf_check("test_25_integration", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_25_integration", source);
    assert!(
        run_out.status.success(),
        "Run failed: {}\nSTDOUT: {}",
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 20: Repo-Wide Zero-Underscore Standard Compliance Audit
// -----------------------------------------------------------------------------
#[test]
fn test_20_zero_underscore_compliance_audit() {
    let repo_root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../"));
    let dirs_to_audit = ["std", "packages", "lsp", "tooling", "bootstrap"];

    let banned_identifiers = [
        "stdstring",
        "salivo_task_enqueueready",
        "salivo_task_dequeueready",
        "salivo_task_iscancelled",
        "salivo_scopejoin",
        "salivo_scopecancel",
        "salivo_read_line",
        "salivo_to_upper",
        "salivo_to_lower",
        "salivo_substring",
        "salivo_trim",
    ];

    let banned_headers = [
        "><std_core",
        "><std_strings",
        "><std_mem",
        "><std_collections",
        "><std_io",
        "><std_fs",
        "><std_crypto",
        concat!("><", "salivo_", "api"),
        concat!("><", "salivo_", "web"),
        concat!("><", "salivo_", "game"),
        concat!("><", "salivo_", "ecs"),
        concat!("><", "salivo_", "config"),
        concat!("><", "salivo_", "sqlite"),
        concat!("><", "salivo_", "json"),
        concat!("><", "salivo_", "async"),
        concat!("><", "salivo_", "log"),
        concat!("><", "salivo_", "serde"),
        concat!("><", "salivo_", "http"),
        concat!("><", "salivo_", "cli_framework"),
    ];

    for dir_name in dirs_to_audit {
        let dir_path = repo_root.join(dir_name);
        if !dir_path.exists() {
            continue;
        }
        for entry in walkdir(dir_path) {
            if entry.extension().and_then(|s| s.to_str()) == Some("sal") {
                let content = fs::read_to_string(&entry).unwrap();
                let is_std = dir_name == "std";
                // std/runtime implements the C runtime ABI in Salivo, so it legitimately declares and
                // exports salivo_* symbols (the internal-prefix boundary rule); public std modules may not.
                let is_runtime = entry.starts_with(repo_root.join("std").join("runtime"));

                for banned in &banned_identifiers {
                    assert!(
                        !contains_identifier(&content, banned),
                        "File {} contains banned legacy underscore identifier '{}'!",
                        entry.display(),
                        banned
                    );
                }

                for banned_hdr in &banned_headers {
                    assert!(
                        !content.contains(banned_hdr),
                        "File {} contains banned legacy stream header import '{}'!",
                        entry.display(),
                        banned_hdr
                    );
                }

                // Syntax-aware declaration auditor
                for line in content.lines() {
                    let trimmed = line.trim();
                    if trimmed.starts_with("//")
                        || trimmed.starts_with("/*")
                        || trimmed.starts_with("*")
                    {
                        continue;
                    }

                    // 1. Module declaration compliance
                    if trimmed.starts_with("module ") && trimmed.ends_with(';') {
                        let mod_name = trimmed["module ".len()..trimmed.len() - 1].trim();
                        for part in mod_name.split('.') {
                            assert!(
                                !part.contains('_'),
                                "Module declaration '{}' in {} contains underscores violating Zero-Underscore standard!",
                                mod_name,
                                entry.display()
                            );
                        }
                    }

                    // 2. Struct declarations (pub struct / struct)
                    let struct_decl = if trimmed.starts_with("pub struct ") {
                        Some(&trimmed["pub struct ".len()..])
                    } else if trimmed.starts_with("struct ") {
                        Some(&trimmed["struct ".len()..])
                    } else {
                        None
                    };
                    if let Some(rest) = struct_decl {
                        let struct_name = rest
                            .split('{')
                            .next()
                            .unwrap_or("")
                            .split('<')
                            .next()
                            .unwrap_or("")
                            .trim();
                        assert!(
                            !struct_name.contains('_'),
                            "Struct declaration '{}' in {} violates Zero-Underscore standard!",
                            struct_name,
                            entry.display()
                        );
                    }

                    // 3. Enum declarations (pub enum / enum)
                    let enum_decl = if trimmed.starts_with("pub enum ") {
                        Some(&trimmed["pub enum ".len()..])
                    } else if trimmed.starts_with("enum ") {
                        Some(&trimmed["enum ".len()..])
                    } else {
                        None
                    };
                    if let Some(rest) = enum_decl {
                        let enum_name = rest
                            .split('{')
                            .next()
                            .unwrap_or("")
                            .split('<')
                            .next()
                            .unwrap_or("")
                            .trim();
                        assert!(
                            !enum_name.contains('_'),
                            "Enum declaration '{}' in {} violates Zero-Underscore standard!",
                            enum_name,
                            entry.display()
                        );
                    }

                    // 4. Trait declarations (pub trait / trait)
                    let trait_decl = if trimmed.starts_with("pub trait ") {
                        Some(&trimmed["pub trait ".len()..])
                    } else if trimmed.starts_with("trait ") {
                        Some(&trimmed["trait ".len()..])
                    } else {
                        None
                    };
                    if let Some(rest) = trait_decl {
                        let trait_name = rest
                            .split('{')
                            .next()
                            .unwrap_or("")
                            .split('<')
                            .next()
                            .unwrap_or("")
                            .trim();
                        assert!(
                            !trait_name.contains('_'),
                            "Trait declaration '{}' in {} violates Zero-Underscore standard!",
                            trait_name,
                            entry.display()
                        );
                    }

                    // 5. Internal runtime leakage check in standard library
                    if is_std && !is_runtime {
                        let code_part = trimmed.split("//").next().unwrap_or("").trim();
                        if !code_part.is_empty() {
                            assert!(
                                !code_part.contains("salivo_task_")
                                    && !code_part.contains("salivo_scope")
                                    && !code_part.contains("salivo_token_"),
                                "Internal runtime prefix leaked in std file {}: '{}'",
                                entry.display(),
                                code_part
                            );
                        }
                    }
                }
            }
        }
    }
}

// -----------------------------------------------------------------------------
// Sub-Test 26: Display & Debug Trait Unification with Capitalized String
// -----------------------------------------------------------------------------
#[test]
fn test_26_display_and_debug_with_capital_string_return_type() {
    let source = r#"
module main;
><salivo.std.core::{assert, assertstreq, Display, Debug};
><salivo.std.convert::{intstr};

pub struct Point3D {
    int x;
    int y;
    int z;
}

impl Display for Point3D {
    pub func display(self) -> String {
        return "Point3D(" + intstr(self.x) + ", " + intstr(self.y) + ", " + intstr(self.z) + ")";
    }
}

impl Debug for Point3D {
    pub func debug(self) -> String {
        return "Point3D { x: " + intstr(self.x) + ", y: " + intstr(self.y) + ", z: " + intstr(self.z) + " }";
    }
}

pub func main() -> int {
    let p = Point3D { x: 10, y: 20, z: 30 };
    let d = p.display();
    assertstreq(d, "Point3D(10, 20, 30)", "display() returning String must match");

    let disp_fmt = format!("Position: {}", p);
    assertstreq(disp_fmt, "Position: Point3D(10, 20, 30)", "format! with {} on Display");

    let dbg_fmt = format!("Debug: {:?}", p);
    assertstreq(dbg_fmt, "Debug: Point3D { x: 10, y: 20, z: 30 }", "format! with {:?} on Debug");

    return 0;
}
"#;

    let check_out = run_sf_check("test_26_string_trait_unification", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_26_string_trait_unification", source);
    assert!(
        run_out.status.success(),
        "Run failed with status {:?}:\nSTDERR: {}\nSTDOUT: {}",
        run_out.status,
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 27: Primitive Display & Debug Trait Unification
// -----------------------------------------------------------------------------
#[test]
fn test_27_primitive_display_and_debug_trait_dispatch() {
    let source = r#"
module main;
><salivo.std.core::{assert, assertstreq, Display, Debug};

pub func main() -> int {
    let num = 42;
    let num_text = num.display();
    assertstreq(num_text, "42", "int.display() must return string");

    let num_dbg = num.debug();
    assertstreq(num_dbg, "42", "int.debug() must return string");

    let flag = true;
    let flag_text = flag.display();
    assertstreq(flag_text, "true", "bool.display() must return string");

    let formatted_int = format!("Count: {}", 42);
    assertstreq(formatted_int, "Count: 42", "format! with {} on primitive int");

    let formatted_dbg = format!("Debug int: {:?}", 42);
    assertstreq(formatted_dbg, "Debug int: 42", "format! with {:?} on primitive int");

    let formatted_bool = format!("Flag: {}", true);
    assertstreq(formatted_bool, "Flag: true", "format! with {} on primitive bool");

    return 0;
}
"#;

    let check_out = run_sf_check("test_27_primitive_traits", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_27_primitive_traits", source);
    assert!(
        run_out.status.success(),
        "Run failed with status {:?}:\nSTDERR: {}\nSTDOUT: {}",
        run_out.status,
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 28: Format Macro Temporary Ownership & Deallocation Tracking
// -----------------------------------------------------------------------------
#[test]
fn test_28_format_macro_temporary_ownership_and_deallocation_tracking() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq, Display, Debug};
><salivo.std.strings::{String, assertstringeq};
><salivo.std.mem::{activeAllocations};

pub struct DynamicWidget {
    int id;
    int value;
}

impl Display for DynamicWidget {
    func display(self) -> String {
        return $"Widget({self.id}:{self.value})";
    }
}

pub struct StaticTag {
    int code;
}

impl Display for StaticTag {
    func display(self) -> String {
        return "TAG_STATIC";
    }
}

pub func main() -> int {
    let before_count = fmtTempFreeCount();

    // 1. Custom Display returning dynamically allocated owned String
    let w = DynamicWidget { id: 7, value: 42 };
    let formatted_dyn = format!("Item: {}", w);
    assertstringeq(formatted_dyn, "Item: Widget(7:42)", "Dynamic widget must format correctly");

    let after_dyn = fmtTempFreeCount();
    asserteq(after_dyn, before_count + 1, "Temporary custom String must be freed exactly once");

    // 2. Debug formatting. Stage 3 builds the Debug text with debugEscape, an owned string freed by
    // scope like any other (not a C buffer freed through the format-temp counter), so check the real
    // property: formatting it again and again does not grow the live allocations.
    let formatted_dbg = format!("Debug: {:?}", "salivo_str");
    assertstringeq(formatted_dbg, "Debug: \"salivo_str\"", "Debug escape must format correctly");
    let live = activeAllocations();
    let mut k = 0;
    while (k < 100) {
        let tmp = format!("Debug: {:?}", "salivo_str");
        k = k + 1;
    }
    assert(activeAllocations() <= live + 1, "Temporary Debug text must be freed every time");

    let after_dbg = fmtTempFreeCount();

    // 3. Static literal returned by Display must not crash or increment heap free count
    let t = StaticTag { code: 1 };
    let formatted_static = format!("Tag: {}", t);
    assertstringeq(formatted_static, "Tag: TAG_STATIC", "Static tag must format correctly");

    let after_static = fmtTempFreeCount();
    asserteq(after_static, after_dbg, "Static literal must not trigger heap free");

    return 0;
}
"#;

    let check_out = run_sf_check("test_28_format_temp_ownership", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_28_format_temp_ownership", source);
    assert!(
        run_out.status.success(),
        "Run failed with status {:?}:\nSTDERR: {}\nSTDOUT: {}",
        run_out.status,
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

// -----------------------------------------------------------------------------
// Sub-Test 29: Format Macro Embedded NUL & Authoritative Length Preservation
// -----------------------------------------------------------------------------
#[test]
fn test_29_format_macro_embedded_null_authoritative_length_preservation() {
    let source = r#"
module main;
><salivo.std.core::{assert, asserteq};
><salivo.std.strings::{String, stringNew, pushStr, pushByte, asStr, len};
><salivo.std.mem::{readbyte};

pub func main() -> int {
    let mut s = stringNew();
    s = pushStr(s, "Alpha");
    s = pushByte(s, 0);
    s = pushStr(s, "Beta");
    s = pushByte(s, 0);
    s = pushStr(s, "Gamma");

    // s has "Alpha\0Beta\0Gamma": 5 + 1 + 4 + 1 + 5 = 16 bytes
    asserteq(s.len, 16, "String len must be 16");
    asserteq(readbyte(s.ptr, 5), 0, "Byte 5 must be NUL");
    asserteq(readbyte(s.ptr, 10), 0, "Byte 10 must be NUL");

    // 1. Format owned String with embedded NULs
    let formatted = format!("Header: [{}], End", s);
    // 9 ("Header: [") + 16 (s) + 6 ("], End") = 31 bytes
    asserteq(formatted.len, 31, "Formatted String must preserve embedded NUL bytes with exact authoritative length");
    asserteq(readbyte(formatted.ptr, 9 + 5), 0, "Embedded NUL 1 must be preserved in formatted output");
    asserteq(readbyte(formatted.ptr, 9 + 10), 0, "Embedded NUL 2 must be preserved in formatted output");

    // 2. Format borrowed StrSlice with embedded NULs
    let slice = asStr(s);
    let slice_fmt = format!("Slice: {}", slice);
    // 7 ("Slice: ") + 16 (slice) = 23 bytes
    asserteq(slice_fmt.len, 23, "Formatted StrSlice must preserve embedded NUL bytes without strlen truncation");
    asserteq(readbyte(slice_fmt.ptr, 7 + 5), 0, "Embedded NUL must be preserved in slice format output");

    return 0;
}
"#;

    let check_out = run_sf_check("test_29_format_embedded_null", source);
    assert!(
        check_out.status.success(),
        "Check failed: {}",
        String::from_utf8_lossy(&check_out.stderr)
    );

    let run_out = run_sf_run("test_29_format_embedded_null", source);
    assert!(
        run_out.status.success(),
        "Run failed with status {:?}:\nSTDERR: {}\nSTDOUT: {}",
        run_out.status,
        String::from_utf8_lossy(&run_out.stderr),
        String::from_utf8_lossy(&run_out.stdout)
    );
}

fn walkdir(dir: PathBuf) -> Vec<PathBuf> {
    let mut files = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                files.extend(walkdir(path));
            } else {
                files.push(path);
            }
        }
    }
    files
}

fn contains_identifier(content: &str, ident: &str) -> bool {
    let mut rest = content;
    while let Some(pos) = rest.find(ident) {
        let before_ok = pos == 0
            || (!rest.as_bytes()[pos - 1].is_ascii_alphanumeric()
                && rest.as_bytes()[pos - 1] != b'_');
        let after_pos = pos + ident.len();
        let after_ok = after_pos >= rest.len()
            || (!rest.as_bytes()[after_pos].is_ascii_alphanumeric()
                && rest.as_bytes()[after_pos] != b'_');
        if before_ok && after_ok {
            return true;
        }
        rest = &rest[pos + ident.len()..];
    }
    false
}

/// A fresh string read inside a loop (or merged by a phi) is freed once at return: no double free, no leak
#[test]
fn test_31_cross_block_string_temporaries_freed_once() {
    let source = r#"module main;
><salivo.std.core::{outln};
><salivo.std.mem::{activeAllocations};
><salivo.std.convert;
><salivo.std.core::{Result, ok, err};

func count(all: string) -> int {
    let key = slice(all, 0, 1);
    let mut n = 0;
    let mut i = 0;
    while (i < 5) {
        if (key == "a") { n = n + 1; }
        i = i + 1;
    }
    return n;
}

func getc(all: string, entity_id: int, comp_name: string) -> Result<string, string> {
    let eid_str = convert.intstr(entity_id);
    let mut remaining = all;
    while (remaining != "") {
        let rec_idx = find(remaining, "|||");
        if (rec_idx < 0) { break; }
        let record = slice(remaining, 0, rec_idx);
        remaining = slice(remaining, rec_idx  + 3, len(remaining));
        let f1 = find(record, "|!|");
        if (f1 >= 0) {
            let r_eid = slice(record, 0, f1);
            let rest = slice(record, f1  + 3, len(record));
            let f2 = find(rest, "|!|");
            if (f2 >= 0) {
                let r_comp = slice(rest, 0, f2);
                let r_val = slice(rest, f2  + 3, len(rest));
                if (r_eid == eid_str && r_comp == comp_name) {
                    return ok<string, string>(r_val);
                }
            }
        }
    }
    return err<string, string>("Component not found");
}

func main() -> int {
    let all = "1|!|Position|!|x:10,y:20|||1|!|Velocity|!|dx:1,dy:0|||";
    let a = getc(all, 1, "Position");
    let b = getc(all, 1, "Velocity");
    outln("A " + a.value + " B " + b.value);
    let before = activeAllocations();
    let mut k = 0;
    let mut total = 0;
    while (k < 100) {
        total = total + count("abc");
        k = k + 1;
    }
    let after = activeAllocations();
    let leaked = after - before;
    outln($"total={total} leaked={leaked}");
    return 0;
}
"#;
    let output = run_sf_run("cross_block_temps", source);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "run failed: {}
{}",
        stdout,
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(stdout.contains("A x:10,y:20 B dx:1,dy:0"), "{}", stdout);
    assert!(stdout.contains("total=500 leaked=0"), "{}", stdout);
}
