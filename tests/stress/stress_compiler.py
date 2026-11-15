import os
import sys

STRESS_DIR = os.path.dirname(os.path.abspath(__file__))

def generate_deep_nesting(filepath, depth=100):
    print(f"Generating extreme deep nesting test ({depth} levels)...")
    expr = "1"
    for i in range(depth):
        expr = f"({expr} + {i + 1})"
    
    code_lines = [
        "module main;",
        "><salivo.std.core::{assert, assertEq, out, outln};",
        "",
        "func main() -> int {",
        f"    let result = {expr};",
        "    outln(\"Extreme deep expression evaluated successfully!\");",
        "    return 0;",
        "}"
    ]
    with open(filepath, "w", encoding="utf-8") as f:
        f.write("\n".join(code_lines))

def generate_massive_volume(filepath, num_funcs=500):
    print(f"Generating extreme massive volume test ({num_funcs} functions)...")
    lines = [
        "module main;",
        "><salivo.std.core::{assert, assertEq, out, outln};",
        ""
    ]
    
    # Generate structs
    for s in range(50):
        lines.append(f"struct Point{s} {{ int x; int y; }}")
    
    # Generate enums
    for e in range(30):
        lines.append(f"enum Status{e} {{ Active, Inactive, Pending }}")
    
    lines.append("")
    
    # Generate helper functions
    for i in range(num_funcs):
        prev = f"func_{i-1}(a)" if i > 0 else "a"
        lines.append(f"func func_{i}(a: int) -> int {{")
        lines.append(f"    let temp_{i} = {prev} + 1;")
        lines.append(f"    return temp_{i};")
        lines.append("}")
        lines.append("")
    
    # Generate main
    lines.append("func main() -> int {")
    lines.append(f"    let final_val = func_{num_funcs - 1}(0);")
    lines.append("    out(\"Extreme massive volume final value: \");")
    lines.append("    outln(final_val);")
    lines.append(f"    assertEq(final_val, {num_funcs}, \"Final value must equal num_funcs\");")
    lines.append("    return 0;")
    lines.append("}")
    
    with open(filepath, "w", encoding="utf-8") as f:
        f.write("\n".join(lines))

def generate_match_explosion(filepath, num_variants=20):
    print(f"Generating extreme match explosion test ({num_variants} variants)...")
    lines = [
        "module main;",
        "><salivo.std.core::{assert, assertEq, outln};",
        "",
        "enum ExtremeEnum {"
    ]
    for v in range(num_variants):
        lines.append(f"    Variant{v},")
    lines.append("}")
    lines.append("")
    
    lines.append("func evaluate_variant(val: ExtremeEnum) -> int {")
    lines.append("    match val {")
    for v in range(num_variants):
        lines.append(f"        ExtremeEnum::Variant{v} => {v},")
    lines.append("    }")
    lines.append("}")
    lines.append("")
    
    lines.append("func main() -> int {")
    lines.append("    outln(\"START MATCH TEST\");")
    lines.append("    let res1 = evaluate_variant(ExtremeEnum::Variant0);")
    lines.append("    assertEq(res1, 0, \"Variant0 must evaluate to 0\");")
    lines.append(f"    let res_last = evaluate_variant(ExtremeEnum::Variant{num_variants - 1});")
    lines.append(f"    assertEq(res_last, {num_variants - 1}, \"Last variant must match\");")
    lines.append("    outln(\"[EXTREME MATCH] Match arms evaluation PASSED!\");")
    lines.append("    return 0;")
    lines.append("}")
    
    with open(filepath, "w", encoding="utf-8") as f:
        f.write("\n".join(lines))

if __name__ == "__main__":
    generate_deep_nesting(os.path.join(STRESS_DIR, "deep_nesting.sal"), depth=100)
    generate_massive_volume(os.path.join(STRESS_DIR, "massive_volume.sal"), num_funcs=500)
    generate_match_explosion(os.path.join(STRESS_DIR, "match_explosion.sal"), num_variants=20)
    print("Extreme compiler stress test files generated successfully!")
