"""The runtime-module features, compiled straight with a Stage 3 compiler (sf's own front end would
reject `extern` / `threadlocal` in a user file). SALIVO_RUNTIME_TEST=1 lets a user file use them.

    python tests/runtime_feat/run.py [--comp=PATH] [--backend=llvm|kiln|both] [name ...]

Every positive test prints "OK <name>"; the TRAPS programs must exit non-zero (wrap_checked: an ordinary function still traps; vecoob_*: Vec index panics); the neg_*
files must be rejected with a front-end error (no SALIVO_RUNTIME_TEST).
"""
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
comp = os.environ.get("SALIVO_STAGE3_COMPILER") or os.path.join(ROOT, "build", "stage3.exe")
backends = ["llvm", "kiln"]
names = []
for a in sys.argv[1:]:
    if a.startswith("--comp="):
        comp = a[7:]
    elif a.startswith("--backend="):
        backends = ["llvm", "kiln"] if a[10:] == "both" else [a[10:]]
    else:
        names.append(a)
OUT = os.path.join(ROOT, "build", "runtime_feat")
os.makedirs(OUT, exist_ok=True)
windows = os.name == "nt"

POSITIVE = ["owner_literals", "value_calls", "view_lives", "lea_args", "absent_payload", "global_store", "modules", "decl_order", "void_ok", "global_types", "nested_set", "type_names", "builtin_names", "runtime_names", "borrow_copy", "borrow_view", "local_names", "first_value", "issue36", "try_get", "try_error", "letter_case", "std_small", "regex_forms", "path_parts", "generic_std_name", "sync_waits", "thread_memory", "thread_handover", "arena_threads", "db_changed", "db_reuse", "db_tables", "db_url", "text_build", "db_wire", "mongo_decimal", "enum_args_known", "web_h2_table", "thread_blocks", "blocking_values", "lock_slice", "net_handles", "net_close", "web_client_cut", "jwt_lists", "web_error_page", "io_handles", "lent_fields", "env_own", "second_name", "param_values", "code_after_return", "field_from_call", "owner_names", "text_strings", "text_types", "text_of", "number_of", "enum_type_params", "none_types", "match_patterns", "library_names", "function_names", "std_edges", "enum_nested", "payload_types", "math_accuracy", "own_std_names", "total_ranges", "bool_compare", "shared_read", "map_text_value", "loop_first", "shared_binding", "member_types", "string_free", "u3_misc", "rtstr_diff", "rtstr_dead", "alloc_diff", "cfile_diff", "task_diff", "thread_diff", "aio_diff", "http_diff", "fnvalue_scope", "str_leak", "db_diff", "db_leak", "db_stress", "wrap", "atomic", "tls", "os_layer", "net", "mem", "fmt", "fs", "fs_durable", "fs_unicode", "fs_long", "env", "process", "sysinfo", "ident", "time", "sync", "compress", "crypto", "rsa", "shims", "immut_ok", "edge_a", "edge_b", "edge_c", "text_scale", "fs_copymode", "fs_dirread", "fs_kind", "fs_clean", "io_stdout", "clibc_diff", "view_updated", "stored_then_left", "push_viewed", "drop_then", "global_grow", "drop_field", "drop_value", "const_names", "own_print", "shared_set", "no_memory", "tensor_shape", "find_far", "debug_text", "regex_long", "physics_rays", "many_entities", "kept_through", "checked_bounds", "box_arc", "stored_then_read", "generic_impl", "drop_in_loop", "port_taken", "crypto_std", "crypto_vectors", "pem_files", "ip_parse", "tls_settings", "tls_server", "second_close", "try_errors", "try_std", "std_impls", "try_reserve", "own_error_names", "own_error_import", "module_named", "method_named"] + (["extern_win", "callback", "gfx", "gfx_diff", "gfx_f32", "gfx_light"] if windows else ["extern_posix", "read_proc", "child_handles", "child_sigpipe", "process_count", "read_kinds", "disk_full"] + (["seed_posix"] if sys.platform == "linux" else []))
# name: (SALIVO_OVERFLOW_CHECKS on, text the output must contain)
TRAPS = {
    "wrap_checked": (True, ""),
    "vecoob_remove": (False, "Vec::remove"),
    "vecoob_insert": (False, "Vec::insert"),
    "vecoob_swapremove": (False, "Vec::swapRemove"),
}

NEGATIVE = {
    "neg_drop_option": "cannot drop borrowed binding 'b'",
    "neg_drop_field_view": "cannot drop field 'v' of 'q': 'a' borrows it and is used afterwards",
    "neg_drop_field_read": "field 'q.v' is used after it was dropped",
    "neg_drop_shared": "cannot drop 'b': 'a' is the same value and is used afterwards",
    "neg_drop_read": "'v' is used after it was moved or dropped",
    "neg_bool_to_int": "SEM083: 'strint' converts a string, found bool",
    "neg_bit_not_float": "bit operator '~' requires an int operand",
    "neg_field_comma": "expected ',' after field 'a' in struct 'Pair'",
    "neg_call_variable": "'f' is not callable: it is a variable",
    "neg_void_let": "'nothing' returns nothing: its result cannot be used as a value",
    "neg_void_arg": "'nothing' returns nothing: its result cannot be used as a value",
    "neg_void_if": "'nothing' returns nothing: its result cannot be used as a value",
    "neg_assert_text": "argument 1 of 'assertEq' expects int, found string: use assertStrEq",
    "neg_assertne_text": "argument 2 of 'assertNe' expects int, found string: use assertStrNe",
    "neg_type_names": "expected 'int', found 'Vec'",
    "neg_type_names2": "'Span' has no member 'zz'",
    "neg_index": "elements are not read with [ ]: use get<T>(v, i)",
    "neg_extern_user": "only allowed in runtime and std modules",
    "neg_threadlocal_user": "only allowed in runtime and std modules",
    "neg_import_runtime": "runtime modules cannot be imported",
    "neg_keyword_name": "'in' is a keyword and cannot be the name of a variable",
    "neg_immutable_let": "'x' is reassigned here but declared immutable: declare it 'let mut x'",
    "neg_local_names": "'string' is reassigned here but declared immutable: declare it 'let mut string' (declared on line 5)",
    "neg_view_new_text": "a StrSlice shows a text that is stored somewhere else",
    "neg_view_local": "SEM080",
    "neg_view_option": "SEM080",
    "neg_view_block": "SEM080",
    "neg_view_address": "SEM080",
    "neg_view_field": "SEM080",
    "neg_view_parameter": "SEM080",
    "neg_view_step": "SEM080",
    "neg_function_number": "SEM088",
    "neg_number_argument": "expected float, found int: write it with a decimal point",
    "neg_number_field": "expected int, found float: convert it with `:int`",
    "neg_result_argument": "expected string, found Result<string,IoError>",
    "neg_block_end": "'y' does not exist here: the block that declares it has ended",
    "neg_no_value": "'p' may have no value here",
    "neg_member_option": "'Option<int>' has no member 'is_ok'",
    "neg_member_enum": "'WebError' has no member 'message'",
    "neg_member_own_enum": "'Color' has no member 'message'",
    "neg_if_container": "SEM049",
    "neg_file_statement": "SYN028: expected a declaration (func, struct, enum, trait, impl, const, let, type or an import), found 'outln'",
    "neg_import_list": "expected ';' after the import, found 'max'",
    "neg_import_end": "expected ';' after the import, found 'func'",
    "neg_const_end": "expected ';' after the 'const' declaration, found 'func'",
    "neg_field_name": "expected a field name in struct 'P', found '5'",
    "neg_variant_name": "expected a variant name in enum 'E', found a string literal",
    "neg_parameter_comma": "expected ',' or ')' after the parameter 'a' of 'add', found 'b'",
    "neg_trait_item": "expected 'func' or 'type' in trait 'Show', found 'show'",
    "neg_impl_head": "expected 'for' or '{' in the head of an impl, found 'P'",
    "neg_salivo_import": "unresolved import 'salivo.fake.core': the modules of the standard library are 'salivo.std.<name>'",
    "neg_literal_comma": "expected ',' or '}' after the field 'a' of a 'P' literal, found '0'",
    "neg_literal_colon": "expected ':' after the field 'b' of a 'P' literal, found '2'",
    "neg_argument_comma": "expected ',' or ')' after an argument of 'add', found '2'",
    "neg_for_update": "expected ')' after the update of the for loop, found 'i'",
    "neg_left_operand": "expected expression, found '&&'",
    "neg_const_pattern": "SEM058: non-exhaustive match: no arm for Some with other values",
    "neg_global_type": "SEM052: global 'g' is declared string, found int",
    "neg_global_assign": "expected int, found string",
    "neg_global_float": "SEM052: global 'g' is declared float, found int: write it with a decimal point",
    "neg_type_empty": "expected a type, found '>'",
    "neg_type_count": "'mapNew' takes two type arguments, found 'string'",
    "neg_map_length": "expected HashMap<bool,int>, found HashMap<string,int>",
    "neg_variant_number": "a variant cannot be given a number: write 'A' without '= ...'",
    "neg_function_value": "'activeAllocations' is a function: call it with its arguments in parentheses",
    "neg_builtin_count": "argument count mismatch for function 'push': expected 2, found 1",
    "neg_modifier": "SYN030: unknown modifier 'foo' in a template",
    "neg_char_text": "expected string, found char: `chr(c)` of salivo.std.text makes a text of it",
    "neg_enum_text": "expected string, found Color",
    "neg_enum_other": "expected Color, found Shape",
    "neg_enum_from_text": "expected Color, found string",
    "neg_type_commas": "expected",
    "neg_type_two_names": "expected",
    "neg_member_name": "SYN025: expected a member name after '.', found '.'",
    "neg_variant_after": "SYN025: expected a name after '::', found ';'",
    "neg_trait_parameter": "SYN024: expected a parameter name in 'weight', found '9'",
    "neg_import_path": "SYN010: expected ';' after the import, found '::'",
    "neg_import_package": "SEM047: unresolved import 'salivostd.mem",
    "neg_field_twice": "struct literal 'P' gives field 'a' twice",
    "neg_type_argument_name": "unknown type 'Zed'",
    "neg_equal_struct": "'==' cannot compare values of type P: compare its fields",
    "neg_key_struct": "values of type P cannot be keys",
    "neg_struct_argument": "expected P, found Q",
    "neg_vec_argument": "expected Vec<int>, found Vec<string>",
    "neg_number_push": "expected float, found int: convert it with `:float`",
    "neg_payload_type": "expected int, found string",
    "neg_match_value": "non-exhaustive match: no arm for other values",
    "neg_match_option": "non-exhaustive match: no arm for None",
    "neg_match_payload": "non-exhaustive match: no arm for E::Num with other values",
    "neg_match_variant": "unknown enum variant 'E::C'",
    "neg_match_falls": "'f' declares a return type but its body can end without returning a value",
    "neg_brace_open": "'{' is never closed (line 4,",
    "neg_brace_close": "'}' closes nothing",
    "neg_paren_open": "'(' is never closed",
    "neg_semicolon": "expected ';' after statement, found 'return'",
    "neg_main_text": "'main' returns the exit code of the program",
    "neg_float_bits": "bit operator '&' requires int operands, found 'float' and 'float'",
    "neg_try_caller": "the function around it must return a Result or an Option",
    "neg_try_error": "has a method `toError(self) -> Fault`",
    "neg_try_place": "'?' cannot stand here",
    "neg_type_arguments": "'Vec' takes one type argument, found 'Vec<int,string>'",
    "neg_method": "unknown method 'nope'",
    "neg_set_value": "'set' returns nothing: its result cannot be used as a value",
    "neg_type_call": "'float' is a type, not a function: write x:float to convert a value",
    "neg_generic_enum": "SYN031: the type arguments of 'Either' cannot be told here: write 'Either<L, R>::Right'",
    "neg_generic_enum_payload": "expected int, found string",
    "neg_type_argument_count": "SYN032: 'Box' takes 1 type argument, found 2",
    "neg_shadowed_std": "argument count mismatch for function 'round': expected 2, found 1",
    "neg_field_write": "a field of 'p' is assigned here but 'p' is declared immutable",
    "neg_missing_field": "struct literal 'Pair' is missing field 'b'",
    "neg_dup_variant": "duplicate variant 'Red' in enum 'Color'",
    "neg_recursive_instantiation": "recursive instantiation never terminates",
}


def source_of(name):
    """The file of a test. clibc_diff names functions of the Windows C library; elsewhere they have other names."""
    path = os.path.join(HERE, name + ".sal")
    if windows or name != "clibc_diff":
        return path
    with open(path, encoding="utf-8") as f:
        text = f.read()
    errno = '"__error"' if sys.platform == "darwin" else '"__errno_location"'
    for win, posix in (('"_time64"', '"time"'), ('"_localtime64"', '"localtime"'), ('"_errno"', errno)):
        assert text.count(win) == 1, win
        text = text.replace(win, posix)
    path = os.path.join(OUT, name + ".sal")
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    return path


def compile_one(name, backend, hook, overflow=True, target=None):
    env = dict(os.environ)
    env["PATH"] = env["PATH"] + r";C:\Program Files\LLVM\bin"
    env["SALIVO_SOURCE_FILE"] = source_of(name)
    exe = os.path.join(OUT, "%s_%s.exe" % (name, backend))
    env["SALIVO_BOOTSTRAP_OUTPUT"] = exe
    env["SALIVO_STAGE3_DIR"] = os.path.join(ROOT, "compiler", "stage3")
    env["SALIVO_STD_DIR"] = os.path.join(ROOT, "std")
    if sys.platform != "darwin":  # on a Mac the compiler knows its own target
        env["SALIVO_TARGET_OS"] = "windows" if windows else "linux"
        env["SALIVO_TARGET_TRIPLE"] = "x86_64-pc-windows-msvc" if windows else "x86_64-unknown-linux-gnu"
    env.pop("SALIVO_RUNTIME_TEST", None)
    env.pop("SALIVO_OVERFLOW_CHECKS", None)
    if hook:
        env["SALIVO_RUNTIME_TEST"] = "1"
    if overflow:
        env["SALIVO_OVERFLOW_CHECKS"] = "1"
    if backend == "kiln":
        env["SALIVO_BACKEND"] = "kiln"
    else:
        env.pop("SALIVO_BACKEND", None)
    if os.path.exists(exe):
        os.remove(exe)
    if target:
        env["SALIVO_TARGET_OS"], env["SALIVO_TARGET_TRIPLE"] = target
        env["SALIVO_SYSROOT"] = OUT
    r = subprocess.run([comp], cwd=ROOT, env=env, capture_output=True, text=True, errors="replace")
    return exe, r.returncode, r.stdout + r.stderr


fails = 0


def check(label, ok, detail=""):
    global fails
    print(("PASS " if ok else "FAIL ") + label)
    if not ok:
        fails += 1
        print("    " + detail.strip().replace("\n", "\n    ")[-1500:])


for backend in backends:
    for name in POSITIVE:
        if names and name not in names:
            continue
        exe, rc, log = compile_one(name, backend, True)
        if rc != 0 or not os.path.exists(exe):
            check("%s [%s] compile" % (name, backend), False, log)
            continue
        r = subprocess.run([exe], capture_output=True, text=True, errors="replace", timeout=120)
        check("%s [%s]" % (name, backend), r.returncode == 0 and ("OK " + name.split("_")[0]) in r.stdout, r.stdout + r.stderr)
    # Programs that must stop with a non-zero exit before printing "after" (and print the expected text, if any)
    for tname, (overflow, want) in TRAPS.items():
        if names and tname not in names:
            continue
        exe, rc, log = compile_one(tname, backend, overflow)
        if rc != 0 or not os.path.exists(exe):
            check("%s [%s] compile" % (tname, backend), False, log)
            continue
        r = subprocess.run([exe], capture_output=True, text=True, errors="replace", timeout=60)
        check("%s [%s] traps" % (tname, backend), r.returncode != 0 and "after" not in r.stdout and want in r.stdout + r.stderr, r.stdout + r.stderr)

for name, text in NEGATIVE.items():
    if names and name not in names:
        continue
    exe, rc, log = compile_one(name, "llvm", False)
    check("%s rejected" % name, rc != 0 and text in log, log)

# Kiln with its optimizer switched off (SALIVO_KILN_OPT=0, for debugging and for half of scripts/fuzz_sal.py)
if "kiln" in backends and (not names or "kiln_noopt" in names):
    os.environ["SALIVO_KILN_OPT"] = "0"
    for name in ["try_get", "try_error", "owner_literals", "value_calls"]:
        exe, rc, log = compile_one(name, "kiln", True)
        r = subprocess.run([exe], capture_output=True, text=True, errors="replace", timeout=120) if rc == 0 and os.path.exists(exe) else None
        check("%s [kiln, no optimizer]" % name, r is not None and r.returncode == 0 and ("OK " + name.split("_")[0]) in r.stdout, r.stdout + r.stderr if r else log)
    del os.environ["SALIVO_KILN_OPT"]

# macOS code generation on any host: the small program must get as far as the missing library of the Mac. macOS keeps the C
# runtime, so a function that only the Salivo runtime modules define is undefined in this target alone.
if not names or "mac_codegen" in names:
    exe, rc, log = compile_one("void_ok", "kiln", True, target=("macos", "arm64-apple-macosx13.0.0"))
    check("mac_codegen", rc == 0 or "no libSystem.B.tbd found" in log, log)

# sf --trace-ownership: own_trace.sal names after `//~` what the compiler must say about that line, and nothing else may be
# said. The program and its IR are the same with and without the trace.
for backend in backends:
    if names and "own_trace" not in names:
        continue
    os.environ["SALIVO_DUMP"] = "ir"
    exe, rc, plain = compile_one("own_trace", backend, False)
    ir = open(exe + ".ll", "rb").read() if os.path.exists(exe + ".ll") else b""
    os.environ["SALIVO_TRACE_OWNERSHIP"] = "*"
    exe, rc, log = compile_one("own_trace", backend, False)
    ir_traced = open(exe + ".ll", "rb").read() if os.path.exists(exe + ".ll") else b"none"
    os.environ["SALIVO_TRACE_OWNERSHIP"] = "leaks"
    exe, rc, one = compile_one("own_trace", backend, False)
    del os.environ["SALIVO_TRACE_OWNERSHIP"], os.environ["SALIVO_DUMP"]
    want = []
    for number, text in enumerate(open(os.path.join(HERE, "own_trace.sal"), encoding="utf-8"), 1):
        if "//~" in text:
            want += ["own: (line %d) %s" % (number, t.strip()) for t in text.split("//~")[1].split(" | ")]
    got = [x for x in log.splitlines() if x.startswith("own: ")]
    check("own_trace [%s] lines" % backend, sorted(got) == sorted(want), "\n".join(["missing: " + x for x in want if x not in got] + ["not expected: " + x for x in got if x not in want]))
    check("own_trace [%s] same code, silent without it, one function" % backend, ir == ir_traced and "own: " not in plain and
          [x for x in one.splitlines() if x.startswith("own: ")] == [x for x in got if ") leaks: " in x], plain[-300:] + one[-900:])

# Linux windows: input must not wait in the buffer behind an answer of the X server (x11_server.py plays the server)
if sys.platform == "linux" and (not names or "x11_wait" in names):
    for backend in backends:
        exe, rc, log = compile_one("x11_wait", backend, True)
        if rc != 0 or not os.path.exists(exe):
            check("x11_wait [%s] compile" % backend, False, log)
            continue
        r = subprocess.run([sys.executable, os.path.join(HERE, "x11_server.py"), exe], capture_output=True, text=True, errors="replace", timeout=120)
        check("x11_wait [%s]" % backend, r.returncode == 0 and "OK x11" in r.stdout, r.stdout + r.stderr)

# total func: the lines of neg_total_ranges.sal marked with BAD are refused, and no others
if not names or "neg_total_ranges" in names:
    exe, rc, log = compile_one("neg_total_ranges", "llvm", False)
    source = open(os.path.join(HERE, "neg_total_ranges.sal"), encoding="utf-8").read().splitlines()
    want = {n for n, text in enumerate(source, 1) if "// BAD" in text}
    got = {int(x.split("(line ")[1].split(",")[0]) for x in log.splitlines() if "SEM085" in x and "(line " in x}
    check("neg_total_ranges", rc != 0 and got == want, "accepted: %s, refused: %s" % (sorted(want - got), sorted(got - want)))

print("FAILED: %d" % fails if fails else "ALL PASSED")
sys.exit(1 if fails else 0)
