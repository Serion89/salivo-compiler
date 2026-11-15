// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use salivo_backend::target::SalivoOptLevel;
use salivo_cli::exec_cache::ExecCache;
use std::fs;

#[test]
fn test_cache_invalidation_rules() {
    let tmp_dir = std::env::temp_dir().join("salivo_cache_inv_test");
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).unwrap();

    let main_sal = tmp_dir.join("main.sal");
    let lock_file = tmp_dir.join("salivo.lock");
    let toml_file = tmp_dir.join("salivo.toml");

    let source_v1 = "module main;\n\nfunc main() -> int {\n    outln(\"v1\");\n    return 0;\n}\n";
    let source_v2 = "module main;\n\nfunc main() -> int {\n    outln(\"v2\");\n    return 0;\n}\n";

    fs::write(&main_sal, source_v1).unwrap();
    fs::write(
        &toml_file,
        "[package]\nname = \"cache-pkg\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    fs::write(&lock_file, "# Lockfile v1\n").unwrap();

    // 1. Compute key for source v1 at default opt level
    let key1 = ExecCache::compute_cache_key(source_v1, &main_sal, SalivoOptLevel::Default);

    // Test Rule 1: Unchanged source produces identical cache key
    let key1_repeat = ExecCache::compute_cache_key(source_v1, &main_sal, SalivoOptLevel::Default);
    assert_eq!(
        key1, key1_repeat,
        "Rule 1 Failed: Identical source produced different cache key!"
    );

    // Test Rule 2: Modified source invalidates cache key
    fs::write(&main_sal, source_v2).unwrap();
    let key2 = ExecCache::compute_cache_key(source_v2, &main_sal, SalivoOptLevel::Default);
    assert_ne!(
        key1, key2,
        "Rule 2 Failed: Modified source did not invalidate cache key!"
    );

    // Test Rule 3: Modified salivo.toml (dependency change) invalidates cache key
    fs::write(
        &toml_file,
        "[package]\nname = \"cache-pkg\"\nversion = \"1.0.1\"\n",
    )
    .unwrap();
    let key3 = ExecCache::compute_cache_key(source_v2, &main_sal, SalivoOptLevel::Default);
    assert_ne!(
        key2, key3,
        "Rule 3 Failed: Modified salivo.toml did not invalidate cache key!"
    );

    // Test Rule 4: Modified salivo.lock invalidates cache key
    fs::write(&lock_file, "# Lockfile v2 - updated dep\n").unwrap();
    let key4 = ExecCache::compute_cache_key(source_v2, &main_sal, SalivoOptLevel::Default);
    assert_ne!(
        key3, key4,
        "Rule 4 Failed: Modified salivo.lock did not invalidate cache key!"
    );

    // Test Rule 5: Modified optimization level invalidates cache key
    let key_debug = ExecCache::compute_cache_key(source_v2, &main_sal, SalivoOptLevel::Debug);
    let key_o3 = ExecCache::compute_cache_key(source_v2, &main_sal, SalivoOptLevel::Aggressive);
    assert_ne!(
        key_debug, key_o3,
        "Rule 5 Failed: Different optimization levels produced identical cache key!"
    );
}
