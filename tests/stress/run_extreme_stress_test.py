import os
import sys
import time
import subprocess

SF_BIN = os.path.abspath("target/release/sf.exe")
if not os.path.exists(SF_BIN):
    SF_BIN = os.path.expanduser(r"~\.salivo\bin\sf.exe")
STRESS_DIR = os.path.abspath("tests/stress")

def run_cmd(cmd, timeout=60):
    start = time.time()
    try:
        res = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)
        duration = time.time() - start
        return res.returncode, res.stdout, res.stderr, duration
    except subprocess.TimeoutExpired:
        return -1, "", "TIMEOUT", timeout

def main():
    print("=========================================================================")
    print("       SALIVO EXTREME LEVEL STRESS TEST & BENCHMARK SUITE               ")
    print("=========================================================================")
    print(f"Compiler Binary: {SF_BIN}")
    if not os.path.exists(SF_BIN):
        print("ERROR: Compiler binary sf.exe not found! Please build release binary first.")
        sys.exit(1)

    # 1. Generate Stress Test Files
    print("\n--- PHASE 1: GENERATING COMPILER STRESS SUITES ---")
    ret, out, err, dur = run_cmd([sys.executable, os.path.join(STRESS_DIR, "stress_compiler.py")])
    print(out)
    if ret != 0:
        print(f"Failed to generate stress files: {err}")
        sys.exit(1)

    stress_files = [
        ("Deep Expression Nesting (100 levels)", os.path.join(STRESS_DIR, "deep_nesting.sal")),
        ("Massive Code Volume (500 funcs)", os.path.join(STRESS_DIR, "massive_volume.sal")),
        ("Multi-Component Extreme Verification Suite", os.path.join(STRESS_DIR, "extreme_verification_suite.sal")),
    ]

    # 2. Compiler Pipeline Stress
    print("\n--- PHASE 2: COMPILER PIPELINE STRESS & IR LOWERING ---")
    pipeline_results = []
    for name, fpath in stress_files:
        print(f"\n[STRESS TEST] {name} ({os.path.basename(fpath)})")
        
        # Check command
        code_chk, _, err_chk, dur_chk = run_cmd([SF_BIN, "check", fpath])
        print(f"  -> sf check : {'PASS' if code_chk == 0 else 'FAIL'} ({dur_chk:.3f}s)")
        if code_chk != 0:
            print(f"     stderr: {err_chk[:300]}")

        # AST command
        code_ast, _, err_ast, dur_ast = run_cmd([SF_BIN, "ast", fpath])
        print(f"  -> sf ast   : {'PASS' if code_ast == 0 else 'FAIL'} ({dur_ast:.3f}s)")

        # HIR command
        code_hir, _, err_hir, dur_hir = run_cmd([SF_BIN, "hir", fpath])
        print(f"  -> sf hir   : {'PASS' if code_hir == 0 else 'FAIL'} ({dur_hir:.3f}s)")

        # SSA command
        code_ssa, _, err_ssa, dur_ssa = run_cmd([SF_BIN, "ssa", fpath])
        print(f"  -> sf ssa   : {'PASS' if code_ssa == 0 else 'FAIL'} ({dur_ssa:.3f}s)")

        # IR (LLVM IR) command
        code_ir, _, err_ir, dur_ir = run_cmd([SF_BIN, "ir", fpath])
        print(f"  -> sf ir    : {'PASS' if code_ir == 0 else 'FAIL'} ({dur_ir:.3f}s)")

        pipeline_results.append({
            "name": name,
            "check": code_chk == 0,
            "ast": code_ast == 0,
            "hir": code_hir == 0,
            "ssa": code_ssa == 0,
            "ir": code_ir == 0,
        })

    # 3. Native Compilation & Execution Stress
    print("\n--- PHASE 3: NATIVE COMPILATION & NATIVE RUNTIME STRESS ---")
    execution_results = []
    for name, fpath in stress_files:
        print(f"\n[BUILD & RUN] {name}")
        code_run, out_run, err_run, dur_run = run_cmd([SF_BIN, "run", fpath], timeout=120)
        status = "PASS" if code_run == 0 else "FAIL"
        print(f"  -> sf run   : {status} ({dur_run:.3f}s)")
        if code_run != 0:
            print(f"     stderr: {err_run}")
        else:
            lines = out_run.strip().split("\n")
            print(f"     Output preview: {lines[0] if lines else ''} ... {lines[-1] if lines else ''}")

        execution_results.append({
            "name": name,
            "status": status,
            "duration": dur_run,
            "stdout": out_run,
            "stderr": err_run
        })

    # 4. Summary Report
    print("\n=========================================================================")
    print("                     EXTREME STRESS TEST SUMMARY                         ")
    print("=========================================================================")
    total_pipeline = len(pipeline_results) * 5
    passed_pipeline = sum(
        sum([r["check"], r["ast"], r["hir"], r["ssa"], r["ir"]])
        for r in pipeline_results
    )
    print(f"Compiler Pipeline Steps: {passed_pipeline}/{total_pipeline} Passed")

    total_exec = len(execution_results)
    passed_exec = sum(1 for r in execution_results if r["status"] == "PASS")
    print(f"Native Program Executions: {passed_exec}/{total_exec} Passed")

    if passed_pipeline == total_pipeline and passed_exec == total_exec:
        print("\nALL STRESS TESTS PASSED PERFECTLY! NO CRASHES OR ICE DETECTED.")
    else:
        print("\nSOME STRESS TESTS FAILED - SEE DETAILED LOGS ABOVE.")

if __name__ == "__main__":
    main()
