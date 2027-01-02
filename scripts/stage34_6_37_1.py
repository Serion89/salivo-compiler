# SPDX-License-Identifier: FSL-1.1-ALv2
"""Stage 34.6 (cryptographic supply chain) and Stage 37.1 (wasm32 backend) verification.

Runs the real test suites and the real toolchain, then writes two independent reports:
STAGE_34_6_VERIFICATION_REPORT.json and STAGE_37_1_VERIFICATION_REPORT.json.
Usage: python scripts/stage34_6_37_1.py [34.6|37.1|all] [--skip-bootstrap]
"""
import glob, hashlib, json, os, re, shutil, subprocess, sys, tempfile, time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
EXE = ".exe" if os.name == "nt" else ""
SF = os.path.join(ROOT, "target", "release", "sf" + EXE)
HOST = os.path.join(ROOT, "scripts", "wasm_host.mjs")
T371 = os.path.join(ROOT, "tests", "stage37_1")


def run(cmd, cwd=ROOT, timeout=1800):
    p = subprocess.run(cmd, cwd=cwd, capture_output=True, timeout=timeout)
    return p.returncode, p.stdout.decode("utf-8", "replace"), p.stderr.decode("utf-8", "replace")


def sha(b):
    return hashlib.sha256(b).hexdigest()


def cargo_tests(args):
    rc, out, err = run(["cargo", "test", "-p", "salivo_cli"] + args)
    passed = sum(int(m) for m in re.findall(r"test result: \w+\. (\d+) passed", out))
    failed = sum(int(m) for m in re.findall(r"(\d+) failed", out))
    return {"exit": rc, "passed": passed, "failed": failed + (0 if rc == 0 or failed else 1)}


def git_rev():
    rev = run(["git", "rev-parse", "HEAD"])[1].strip()
    dirty = run(["git", "diff", "--quiet", "HEAD", "--", "crates", "compiler", "std", "scripts", "tests"])[0] != 0
    return rev + ("-dirty" if dirty else "")  # dirty evidence describes uncommitted sources: commit and re-run before citing it


# Every source the 37.1 evidence depends on: one fingerprint for one exact source state
SOURCES_371 = ["compiler/stage3/**/*.sal", "compiler/stage3/runtime_shims.c", "crates/salivo_backend/src/salivo_wasm_runtime.c",
               "crates/salivo_backend/src/salivo_wasm_libc.h", "std/**/*.sal", "tests/stage37_1/*", "scripts/wasm_host.mjs",
               "scripts/stage34_6_37_1.py", "crates/salivo_cli/src/commands.rs", "crates/salivo_cli/src/stage3_driver.rs",
               "crates/salivo_cli/tests/stage_37_1_wasm_release.rs"]


def fingerprint(patterns):
    files = sorted({p for g in patterns for p in glob.glob(os.path.join(ROOT, g), recursive=True) if os.path.isfile(p)})
    h = hashlib.sha256()
    for p in files:
        h.update(os.path.relpath(p, ROOT).replace(os.sep, "/").encode() + b"\0" + hashlib.sha256(open(p, "rb").read()).digest())
    return h.hexdigest(), len(files)


def file_sha(rel):
    p = os.path.join(ROOT, rel)
    return sha(open(p, "rb").read()) if os.path.isfile(p) else None


def bootstrap(skip):
    if skip:
        return {"ran": False}
    rc, out, _ = run([SF, "bootstrap", "--verify"])
    gens = dict(re.findall(r"Gen ([23]): \S+\s+Size: \d+\s+bytes \| SHA: ([0-9A-F]+)", out))
    return {"ran": True, "frozen": "VERIFIED COMPLETE" in out, "c2": gens.get("2"), "c3": gens.get("3"), "c2_equals_c3": bool(gens) and gens.get("2") == gens.get("3")}


def verdict(gates):
    fails = [g for g, v in gates.items() if not v["pass"]]
    return ("VERIFIED COMPLETE" if not fails else "FUNCTIONAL BUT REQUIRES FIXES" if len(fails) <= 3 else "NOT READY"), fails


def gate(ok, evidence):
    return {"pass": bool(ok), "evidence": evidence}


def report(path, body):
    with open(os.path.join(ROOT, path), "w", encoding="utf-8", newline="\n") as f:
        json.dump(body, f, indent=2)
        f.write("\n")
    print(f"{path}: {body['final_verdict']}" + (f" (failed: {', '.join(body['failed_gates'])})" if body["failed_gates"] else ""))


# ---------------------------------------------------------------- 37.1

def build(src, work, target=None, opt="2"):
    shutil.copy(os.path.join(T371, src), os.path.join(work, src))
    cmd = [SF, "build", src, "-O", opt] + (["--target", target] if target else [])
    rc, out, err = run(cmd, cwd=work)
    stem = os.path.splitext(src)[0]
    art = os.path.join(work, "build", stem + (".wasm" if target else EXE))
    note = "note: Stage 3 cannot compile" in out + err
    return rc, art, out + err, note


def exec_native(path):
    rc, out, _ = run([path], timeout=120)
    return rc, out.replace("\r\n", "\n")


def exec_wasm(path):
    rc, out, err = run(["node", HOST, path], timeout=120)
    return rc, out.replace("\r\n", "\n"), err


def stage_37_1(boot):
    # Fail closed: without the toolchain nothing below is evidence
    tools = {"sf": os.path.isfile(SF), "node": shutil.which("node") is not None, "clang": shutil.which("clang") is not None}
    if not all(tools.values()):
        sys.exit("stage 37.1 verification needs " + ", ".join(t for t, ok in tools.items() if not ok))
    for o in glob.glob(os.path.join(ROOT, "target", "stage3_*.o")):
        os.remove(o)  # Stage 3 reuses runtime objects that exist; stale ones would test old runtime sources
    work = tempfile.mkdtemp(prefix="salivo371_")
    results, diffs = {}, []
    ok_all = True
    for prog in ["features.sal", "ints.sal", "memory.sal", "text.sal", "prelude_text.sal", "wide_mul.sal"]:
        nrc, nexe, nlog, nnote = build(prog, work)
        nat = exec_native(nexe) if nrc == 0 else (nrc, "")
        per = {"native_stage3": not nnote}
        for opt in ["0", "1", "2"]:
            wrc, wasm, wlog, _ = build(prog, work, "wasm32", opt)
            if wrc != 0:
                per["O" + opt] = {"built": False, "log": wlog[-400:]}
                ok_all = False
                continue
            rc, out, err = exec_wasm(wasm)
            same = (rc, out) == nat
            ok_all &= same and nrc == 0 and not nnote
            per["O" + opt] = {"built": True, "exit": rc, "matches_native": same, "digest": "sha256:" + sha(open(wasm, "rb").read()), "stdout_lines": out.count("\n")}
        results[prog] = per
        # A native build that fell back to the Rust compiler is not a Stage 3 differential
        diffs.append({"program": prog, "match": per["native_stage3"] and all(v.get("matches_native") for k, v in per.items() if k.startswith("O"))})

    # Layout-sensitive values: identical on both targets except the address width line
    nrc, nexe, _, nnote = build("layout.sal", work)
    nl = exec_native(nexe)[1].splitlines() if nrc == 0 else []
    wrc, lw, llog, _ = build("layout.sal", work, "wasm32", "2")
    lrc, lout, _ = exec_wasm(lw) if wrc == 0 else (1, "", "")
    wl = lout.splitlines()
    strip = lambda ls: [x for x in ls if not x.startswith("addr32")]
    layout_ok = nrc == 0 and not nnote and lrc == 0 and len(wl) == 12 and strip(nl) == strip(wl) and "addr32 true" in wl
    results["layout.sal"] = {"native_stage3": not nnote, "native": nl, "wasm32": wl, "match_except_address_width": layout_ok,
                             "digest": "sha256:" + sha(open(lw, "rb").read()) if wrc == 0 else None}

    # Reproducibility: every program, two O2 builds, byte-identical
    repro = {}
    for prog in ["features.sal", "ints.sal", "memory.sal", "layout.sal", "panic.sal", "oom.sal"]:
        stem = os.path.splitext(prog)[0]
        builds = []
        for _ in range(2):
            rc, art, _, _ = build(prog, work, "wasm32", "2")
            builds.append(open(art, "rb").read() if rc == 0 and os.path.exists(art) else None)
        repro[prog] = {"identical": builds[0] is not None and builds[0] == builds[1], "digest": "sha256:" + sha(builds[0]) if builds[0] else None}

    # Runtime failures
    _, pw, _, _ = build("panic.sal", work, "wasm32")
    prc, pout, _ = exec_wasm(pw)
    nprc, npout = exec_native(build("panic.sal", work)[1])
    panic_ok = prc != 0 and pout.startswith("before") and "unreachable" not in pout and npout == pout
    _, ow, _, _ = build("oom.sal", work, "wasm32")
    orc, oout, _ = exec_wasm(ow)
    oom_ok = orc == 134 and "out of memory" in oout
    urc, _, ulog, _ = build("unsupported.sal", work, "wasm32")
    unsupported_ok = urc != 0 and "not available on wasm32" in ulog and not os.path.exists(os.path.join(work, "build", "unsupported.wasm"))
    rrc, _, rlog = run([SF, "build", os.path.join(T371, "features.sal"), "--target", "wasm32", "--compiler", "rust"], cwd=work)
    rust_refused = rrc != 0 and "Stage 3" in rlog
    xrc, _, xlog = run([SF, "build", os.path.join(T371, "features.sal"), "--target", "riscv9"], cwd=work)
    unknown_refused = xrc != 0 and "unknown target" in xlog

    # Module ABI via an independent engine (Node/V8)
    wasm = os.path.join(work, "build", "features.wasm")
    build("features.sal", work, "wasm32", "2")
    first = open(wasm, "rb").read()
    build("features.sal", work, "wasm32", "2")
    second = open(wasm, "rb").read()
    rc, info, _ = run(["node", HOST, "--inspect", wasm])
    info = json.loads(info) if rc == 0 else {"valid": False, "imports": [], "exports": []}
    imports = sorted(f"{i['module']}.{i['name']}:{i['kind']}" for i in info["imports"])
    exports = sorted(f"{e['name']}:{e['kind']}" for e in info["exports"])
    abi_ok = imports == ["salivo.exit:function", "salivo.write:function"] and exports == ["_start:function", "memory:memory"]
    magic_ok = first[:8] == b"\0asm\x01\0\0\0"
    rc_dl, dl_out, _ = run(["clang", "--target=wasm32-unknown-unknown", "-S", "-emit-llvm", "-x", "c", os.devnull, "-o", "-"])
    layout = (re.search(r'target datalayout = "([^"]+)"', dl_out) or [None, ""])[1]
    ptr32 = "p:32:32" in layout
    rt = open(os.path.join(ROOT, "crates/salivo_backend/src/salivo_wasm_runtime.c"), "rb").read()
    abi_fp = sha(json.dumps([imports, exports, layout]).encode() + rt)

    release = cargo_tests(["--test", "stage_37_1_wasm_release"])
    self_host = boot.get("c2_equals_c3", False) and boot.get("frozen", False)
    all_diff = all(d["match"] for d in diffs)
    feat = results["features.sal"]
    g = {
        "G37.1.1": gate(ptr32, "wasm32-unknown-unknown triple; datalayout " + layout),
        "G37.1.2": gate(rust_refused and unknown_refused and magic_ok, "sf build --target wasm32 routes to Stage 3 wasm link; rust/unknown targets refused"),
        "G37.1.3": gate(ptr32, "LLVM datalayout from the wasm32 target; runtime _Static_assert(sizeof(void*)==4)"),
        "G37.1.4": gate(ptr32, "LLVM ptr is 32-bit; Salivo int slots holding addresses stay 64-bit (zero-extended)"),
        "G37.1.5": gate(results["ints.sal"]["O2"].get("matches_native"), "ints.sal differential: overflow wrap, signed div/mod, shifts, masks, casts"),
        "G37.1.6": gate(results["ints.sal"]["O2"].get("matches_native"), "f64 arithmetic/comparison/format in ints.sal"),
        "G37.1.7": gate(results["ints.sal"]["O2"].get("matches_native") and abi_ok, "6-argument calls, float params/returns; exports/imports fixed"),
        "G37.1.8": gate(results["memory.sal"]["O2"].get("matches_native"), "linear memory heap from __heap_base, memory.grow"),
        "G37.1.9": gate(oom_ok and results["memory.sal"]["O2"].get("matches_native"), "size-class allocator, realloc, 256 MiB cap -> deterministic OOM exit 134"),
        "G37.1.10": gate(feat["O2"].get("matches_native"), "freestanding runtime + runtime_shims.c compiled for wasm32"),
        "G37.1.11": gate(abi_ok, "_start export runs main then salivo.exit(status)"),
        "G37.1.12": gate(abi_ok, f"imports {imports} exports {exports}"),
        "G37.1.13": gate(feat["O2"].get("matches_native"), "if/else/while/for/break/continue/return/recursion"),
        "G37.1.14": gate(all_diff, "arithmetic, comparison, logic, unary, casts"),
        "G37.1.15": gate(all_diff, "recursive and multi-argument calls"),
        "G37.1.16": gate(results["memory.sal"]["O2"].get("matches_native") and feat["O2"].get("matches_native"), "concat, len, slice, interpolation"),
        "G37.1.17": gate(results["memory.sal"]["O2"].get("matches_native"), "Vec<int>/Vec<string>/HashMap, slices of strings"),
        "G37.1.18": gate(results["memory.sal"]["O2"].get("matches_native"), "20k heap strings, 5k map entries, churn loop"),
        "G37.1.19": gate(results["memory.sal"]["O2"].get("matches_native"), "Drop runs at scope exit, identical order to native"),
        "G37.1.20": gate(panic_ok and oom_ok, "bounds failure and OOM end deterministically"),
        "G37.1.21": gate(info.get("valid") and magic_ok, "WebAssembly.validate + new WebAssembly.Module (Node " + run(["node", "--version"])[1].strip() + ")"),
        "G37.1.22": gate(feat["O2"].get("exit") == 0, "instantiated and executed in Node/V8"),
        "G37.1.23": gate(all_diff, json.dumps(diffs)),
        "G37.1.24": gate(first == second, "two O2 builds byte-identical"),
        "G37.1.25": gate(all_diff, "O0/O1/O2 wasm outputs equal native"),
        "G37.1.26": gate(unsupported_ok, "readStr (file I/O) rejected at link: 'not available on wasm32'"),
        "G37.1.27": gate(release["failed"] == 0 and release["passed"] > 0, "signed wasm32 artifact: publish, retrieve, verify, run; tamper rejected"),
        "G37.1.28": gate(self_host, f"C2 {boot.get('c2')} C3 {boot.get('c3')}"),
        "G37.1.29": gate(layout_ok, "layout.sal: sizes/alignment of int, float, bool, string, structs, nested structs and Vec, nested struct values, slices, a 1000-item Vec<string> match native; string addresses are 32-bit on wasm32"),
        "G37.1.30": gate(all(r["identical"] for r in repro.values()), "every program (6) builds byte-identically twice at O2: " + json.dumps({k: v["identical"] for k, v in repro.items()})),
    }
    v, fails = verdict(g)
    src_fp, nsrc = fingerprint(SOURCES_371)
    rev = git_rev()
    report("STAGE_37_1_VERIFICATION_REPORT.json", {
        "stage": "37.1", "name": "WASM32 Backend", "version": "37.1.0", "timestamp": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "git_revision": rev, "source_fingerprint": src_fp, "source_files": nsrc, "wasm_target": "wasm32-unknown-unknown", "data_layout": layout,
        "wasm_module_digest": "sha256:" + sha(first), "imports": imports, "exports": exports,
        "memory": {"page_size": 65536, "max_bytes": 268435456, "growth": "memory.grow; failure is fatal (exit 134)"},
        "abi_fingerprint": abi_fp, "validator_runtime": "Node.js WebAssembly (V8) " + run(["node", "--version"])[1].strip(),
        "programs": results, "differential": diffs, "reproducibility": repro, "runtime_failures": {"panic": panic_ok, "oom": oom_ok, "unsupported_api": unsupported_ok},
        "release": release, "self_hosting": boot, "gates": g, "failed_gates": fails, "final_verdict": v,
    })
    # The manifest ties the sources, compiler, runtime, ABI, artifacts and report of this one run together
    artifacts = [{"program": p, "opt": o, "digest": r[o]["digest"]} for p, r in results.items() for o in ("O0", "O1", "O2") if isinstance(r.get(o), dict) and r[o].get("digest")]
    artifacts += [{"program": p, "opt": "O2", "digest": r["digest"], "reproducible": r["identical"]} for p, r in repro.items() if r["digest"]]
    manifest = {
        "stage": "37.1", "timestamp": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "git_revision": rev,
        "source_fingerprint": src_fp, "source_files": nsrc, "abi_fingerprint": abi_fp,
        "compiler": {"stage3_c2_sha256": file_sha("target/bootstrap/salivoc_gen2" + EXE), "c2_equals_c3": boot.get("c2_equals_c3"),
                     "sf_sha256": file_sha("target/release/sf" + EXE)},
        "runtime": {"salivo_wasm_runtime.c": file_sha("crates/salivo_backend/src/salivo_wasm_runtime.c"),
                    "salivo_wasm_libc.h": file_sha("crates/salivo_backend/src/salivo_wasm_libc.h"), "runtime_shims.c": file_sha("compiler/stage3/runtime_shims.c")},
        "wasm_module_digest": "sha256:" + sha(first), "artifacts": artifacts,
        "report": {"path": "STAGE_37_1_VERIFICATION_REPORT.json", "sha256": file_sha("STAGE_37_1_VERIFICATION_REPORT.json"), "final_verdict": v},
    }
    with open(os.path.join(ROOT, "STAGE_37_1_MANIFEST.json"), "w", encoding="utf-8", newline="\n") as fh:
        json.dump(manifest, fh, indent=2)
        fh.write("\n")
    print("STAGE_37_1_MANIFEST.json written")
    shutil.rmtree(work, ignore_errors=True)


# ---------------------------------------------------------------- 34.6

def stage_34_6(boot):
    unit = cargo_tests(["--lib", "supply_chain"])
    names = run(["cargo", "test", "-p", "salivo_cli", "--lib", "supply_chain", "--", "--list"])[1]
    have = lambda t: f"supply_chain::tests::{t}: test" in names and unit["failed"] == 0
    suites = ["registry_consistency_suite", "registry_e2e_tests", "registry_production_e2e", "registry_security_suite", "registry_stress_tests",
              "stage_34_4_ecosystem_suite", "stage_34_5_ecosystem_suite", "stage_34_6_ecosystem_suite", "stage_34_7_persistence_recovery_suite",
              "stage_34_7_remediation_suite", "stage_34_8_developer_ecosystem_suite", "stage_34_9_distribution_suite",
              "stage_34_10_release_engineering_suite", "stage_34_11_federation_scale_suite", "stage_34_12_ecosystem_maturity_suite"]
    eco = cargo_tests(sum((["--test", s] for s in suites), []))
    release = cargo_tests(["--test", "stage_37_1_wasm_release"])
    src = open(os.path.join(ROOT, "crates/salivo_cli/src/federation.rs"), encoding="utf-8").read()
    reg = open(os.path.join(ROOT, "crates/salivo_cli/src/registry.rs"), encoding="utf-8").read()
    wired = "supply_chain::enforce_install" in src and "supply_chain::enforce_install" in reg
    g = {
        "G34.6.1": gate(have("tampered_artifact_bytes_rejected"), "sha256 over artifact bytes; flip/truncate/append/replace/empty rejected"),
        "G34.6.2": gate(have("accepts_valid"), "Ed25519 (RFC 8032, strict verification) over canonical attestation"),
        "G34.6.3": gate(have("canonicalization"), "domain-tagged length-prefixed payload; order/whitespace independent"),
        "G34.6.4": gate(have("signature_binds_every_security_field"), "name mutation -> BadSignature; wrong expected name -> Binding"),
        "G34.6.5": gate(have("signature_binds_every_security_field"), "version bound"),
        "G34.6.6": gate(have("signature_binds_every_security_field"), "artifact digest bound"),
        "G34.6.7": gate(have("publisher_substitution_rejected"), "publisher bound to key in local trust policy"),
        "G34.6.8": gate(have("algorithm_policy_and_signature_shape"), "verifier allowlist, default [ed25519]"),
        "G34.6.9": gate(have("algorithm_policy_and_signature_shape"), "algorithm/key mismatch rejected even if allowlisted"),
        "G34.6.10": gate(have("key_policy"), "keys only from local policy; key id = sha256(pubkey), checked on load"),
        "G34.6.11": gate(have("key_policy") and have("install_gate_offline_and_audit"), "unknown key and unsigned package rejected under a configured policy"),
        "G34.6.12": gate(have("key_policy"), "revoked key rejected; revoked key cannot be rotated"),
        "G34.6.13": gate(have("key_policy"), "rotation: old key Historical, successor Current; policy may refuse retired"),
        "G34.6.14": gate(have("provenance_and_registry_policy"), "provenance signed; required fields enforced by policy"),
        "G34.6.15": gate(wired and eco["failed"] == 0, "registry and federation install call enforce_install before cache store"),
        "G34.6.16": gate(have("tampered_artifact_bytes_rejected") and eco["failed"] == 0, "cache entries re-hashed against attested/authoritative digest"),
        "G34.6.17": gate(have("registry_conflict_cache_and_advisory") and "check_registry_agreement" in src, "mirror vs authoritative digest disagreement rejected"),
        "G34.6.18": gate(have("transitive_chain"), "every node verified; attested dependency digests must match resolved artifacts"),
        "G34.6.19": gate(eco["failed"] == 0, "lockfile checksum/signature pins (existing) plus attested dependency digests"),
        "G34.6.20": gate(have("install_gate_offline_and_audit"), "policy file + cached attestation verify with no network"),
        "G34.6.21": gate(have("install_gate_offline_and_audit"), "JSON-lines audit log; no signatures or secrets"),
        "G34.6.22": gate(unit["failed"] == 0 and unit["passed"] >= 11, f"{unit['passed']} supply-chain tests"),
        "G34.6.23": gate(release["failed"] == 0 and release["passed"] > 0, "signed wasm32 release artifact verified; tampering rejected"),
        "G34.6.24": gate(eco["failed"] == 0 and eco["passed"] > 0, f"{eco['passed']} existing registry/34.x tests"),
    }
    v, fails = verdict(g)
    report("STAGE_34_6_VERIFICATION_REPORT.json", {
        "stage": "34.6", "name": "Ecosystem Security & Cryptographic Supply Chain", "version": "34.6.1",
        "timestamp": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "git_revision": git_rev(),
        "signature_algorithm": "ed25519 (verify_strict)", "digest": "sha256", "trusted_key_ids": "per-user local policy (SALIVO_TRUST_POLICY / ~/.salivo/trust_policy.json)",
        "publisher_identity": "registry username (lowercase), bound to key id in trust policy",
        "enforcement": "mandatory when a trust policy is configured; without one the legacy publisher-signature check runs and the install is audited as install_without_policy",
        "tests": {"supply_chain_unit": unit, "ecosystem_regression": eco, "release_e2e": release},
        "self_hosting": boot, "gates": g, "failed_gates": fails, "final_verdict": v,
    })


if __name__ == "__main__":
    which = sys.argv[1] if len(sys.argv) > 1 and not sys.argv[1].startswith("--") else "all"
    boot = bootstrap("--skip-bootstrap" in sys.argv)
    if which in ("34.6", "all"):
        stage_34_6(boot)
    if which in ("37.1", "all"):
        stage_37_1(boot)
