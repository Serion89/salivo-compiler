# SPDX-License-Identifier: FSL-1.1-ALv2
"""Unit tests for scripts/build_sdk.py: python -m unittest scripts/test_build_sdk.py (the LLVM import test needs Windows with LLVM)."""
import os, shutil, subprocess, sys, tempfile, unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import build_sdk as b


class ToolHashes(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        self.hashes = {}
        for t in b.TOOLS:
            with open(os.path.join(self.dir, t + b.EXE), "wb") as fh:
                fh.write(("salivo-built " + t).encode())
            self.hashes[t] = b.sha256_file(os.path.join(self.dir, t + b.EXE))

    def tearDown(self):
        shutil.rmtree(self.dir, ignore_errors=True)

    def test_match(self):
        self.assertTrue(b.verify_tool_hashes(self.dir, self.hashes)[0])

    def test_rust_binary_in_place_of_a_tool_is_rejected(self):
        with open(os.path.join(self.dir, "spm" + b.EXE), "wb") as fh:
            fh.write(b"rust-built spm")
        ok, msg = b.verify_tool_hashes(self.dir, self.hashes)
        self.assertFalse(ok)
        self.assertIn("spm", msg)

    def test_missing_tool_and_missing_hashes_are_rejected(self):
        os.remove(os.path.join(self.dir, "salivolint" + b.EXE))
        self.assertFalse(b.verify_tool_hashes(self.dir, self.hashes)[0])
        self.assertFalse(b.verify_tool_hashes(self.dir, {})[0])


@unittest.skipUnless(b.WINDOWS and os.path.isfile(os.path.join(b.LLVM_BIN, "clang.exe")), "needs Windows with LLVM")
class LlvmImport(unittest.TestCase):
    def build(self, work, name, source, *flags):
        src = os.path.join(work, name + ".c")
        with open(src, "w") as fh:
            fh.write(source)
        subprocess.run([os.path.join(b.LLVM_BIN, "clang.exe"), src, "-o", os.path.join(work, name + ".exe"), *flags],
                       check=True, capture_output=True)

    def test_exe_importing_llvm_c_dll_stops_the_build(self):
        work = tempfile.mkdtemp()
        try:
            self.build(work, "clean", "int main(void){return 0;}")
            b.check_no_llvm_dll(work)  # no exit
            os.remove(os.path.join(work, "clean.exe"))
            self.build(work, "rust_like", "void* LLVMContextCreate(void); int main(void){return LLVMContextCreate()!=0;}",
                       "-L" + os.path.join(b.LLVM_BIN, "..", "lib"), "-lLLVM-C")
            with self.assertRaises(SystemExit) as e:
                b.check_no_llvm_dll(work)
            self.assertIn("rust_like.exe", str(e.exception))
        finally:
            shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    unittest.main()
