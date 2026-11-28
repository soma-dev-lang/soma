#!/usr/bin/env python3
"""The rules of computation, measured on both engines.

One program, one handler per rule: the reference engine (the interpreter)
evaluates it, and — where the native vocabulary can say it — a `[native]`
twin evaluates the same expression. The table records what each answers:
the value and its type, or the kind of the error.

    python3 tools/calc_table.py [--soma PATH]           # writes docs/CALCULATION.md
    python3 tools/calc_table.py [--soma PATH] --check   # fails if the file is not what the engines say

A row where the two engines differ is either a divergence the table names
(`known`), or a failure of this tool: an unnamed divergence does not pass.
"""
import argparse, json, os, shutil, subprocess, sys, tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "docs", "CALCULATION.md")

# (section, the rule in words, parameters, expression, native twin?, known divergence or None)
ROWS = [
    ("Integers", "an Int past 2^53 keeps every digit", "a: Int = 9007199254740993", "a + 1", True, None),
    ("Integers", "an Int past the 64-bit bound promotes: it does not wrap", "a: Int = 9223372036854775807", "a + 1", True, None),
    ("Integers", "…below the lower bound too", "a: Int = -9223372036854775807", "a - 2", True, None),
    ("Integers", "a product past 64 bits promotes", "a: Int = 4611686018427387904", "a * 4", True, None),
    ("Integers", "a product past 128 bits is still exact", "a: Int = 9223372036854775807", "a * a * a", True, None),
    ("Integers", "an Int and a Float add to a Float", "a: Int = 1, b: Float = 0.5", "a + b", True, None),
    ("Integers", "0.1 + 0.2 is the IEEE sum, printed with the shortest digits that round-trip", "a: Float = 0.1, b: Float = 0.2", "a + b", True, None),

    ("Division", "`/` of two Ints that does not divide evenly is a Float", "a: Int = 7, b: Int = 2", "a / b", True, None),
    ("Division", "`/` of two Ints that divides evenly is an Int", "a: Int = 6, b: Int = 2", "a / b", True, None),
    ("Division", "a negative quotient is not truncated", "a: Int = -7, b: Int = 2", "a / b", True, None),
    ("Division", "a division by zero is an error of its own kind, not an infinity", "a: Int = 1, b: Int = 0", "a / b", True, None),
    ("Division", "…but a Float divided by 0.0 is an infinity, not an error — and JSON writes it `null`", "a: Float = 1.0, b: Float = 0.0", "a / b", True, None),
    ("Division", "`idiv` floors toward negative infinity", "a: Int = -7, b: Int = 2", "idiv(a, b)", True, None),
    ("Division", "`%` takes the sign of the divisor", "a: Int = -7, b: Int = 3", "a % b", True, None),
    ("Division", "`%` by zero is the same error", "a: Int = 7, b: Int = 0", "a % b", True, None),
    ("Division", "an even quotient is an Int inside an expression too", "a: Int = -7, b: Int = 1", "to_string(a / b)", True, None),

    ("Equality and order", "an Int equals the Float of the same value", "a: Int = 1, b: Float = 1.0", "a == b", True, None),
    ("Equality and order", "an Int is ordered against a Float by value", "a: Int = 1, b: Float = 1.5", "a < b", True, None),
    ("Equality and order", "two large Ints one apart are different", "a: Int = 9007199254740993, b: Int = 9007199254740992", "a == b", True, None),
    ("Equality and order", "Strings are ordered by code point", "a: String = \"Z\", b: String = \"a\"", "a < b", False, None),
    # (native twin `None`: the rule is a refusal of `soma check`, before any engine runs)
    ("Equality and order", "comparing a String with an Int is refused before anything runs", "a: String = \"1\", b: Int = 1", "a == b", None, None),
    ("Equality and order", "ordering a String against an Int is refused before anything runs", "a: String = \"1\", b: Int = 1", "a < b", None, None),
    ("Equality and order", "`()` equals only `()`", "a: Int = 0", "a == ()", False, None),

    ("Conversion", "`to_int` of a Float truncates toward zero", "a: Float = -3.9", "to_int(a)", True, None),
    ("Conversion", "`to_int` reads a decimal String", "a: String = \"42\"", "to_int(a)", False, None),
    ("Conversion", "`to_int` of a String that is no integer is `()` — not 0, and not an error", "a: String = \"4x\"", "to_int(a)", False, None),
    ("Conversion", "`to_float` of an Int past 2^53 rounds, and says nothing", "a: Int = 9007199254740993", "to_float(a)", True, None),
    ("Conversion", "`to_string` of a Float keeps a decimal point", "a: Float = 2.0", "to_string(a)", True, None),
    ("Conversion", "`to_string` never uses exponent form", "a: Float = 0.0000001", "to_string(a)", True, None),

    ("Indexing", "a List index past the end is an error", "a: Int = 5", "list(1, 2, 3)[a]", False, None),
    ("Indexing", "a negative List index counts from the end", "a: Int = -1", "list(1, 2, 3)[a]", False, None),
    ("Indexing", "a Map key that is absent reads `()`", "a: String = \"x\"", "map(\"k\", 1).get(a)", False, None),
    ("Indexing", "`??` gives the default for `()`", "a: String = \"x\"", "map(\"k\", 1).get(a) ?? 0", False, None),

    ("Serialization", "JSON keeps an Int past 2^53 exact", "a: Int = 9007199254740993", "to_json(a)", False, None),
    ("Serialization", "JSON keeps an Int past 64 bits exact", "a: Int = 9223372036854775807", "to_json(a + 1)", False, None),
    ("Serialization", "a Float that is whole keeps its point in JSON", "a: Float = 2.0", "to_json(a)", False, None),
    ("Serialization", "an Int read back from JSON is the same Int", "a: String = \"9007199254740993\"", "from_json(a) + 1", False, None),
]


def program():
    out = ["// GENERATED by tools/calc_table.py — the rules of computation, one handler per rule.", "cell Calc {"]
    for k, (_, _, params, expr, native, _) in enumerate(ROWS):
        if native is None: continue
        decl = ", ".join(p.split("=")[0].strip() for p in params.split(", "))
        args = ", ".join(p.split("=", 1)[1].strip() for p in params.split(", "))
        out.append(f"    on i{k}({decl}) {{ return {expr} }}")
        if native:
            out.append(f"    on n{k}({decl}) [native] {{ return {expr} }}")
        # what an engine answers: the value and its type, or the kind of the error
        for eng in (["i", "n"] if native else ["i"]):
            out.append(f"    on show_{eng}{k}() {{")
            out.append(f"        let r = try {{ {eng}{k}({args}) }}")
            out.append(f"        if r.error != () {{ return \"error: \" + r.kind }}")
            out.append(f"        return \"{{to_json(r.value)}} : {{type_of(r.value)}}\"")
            out.append("    }")
    out.append("}")
    return "\n".join(out) + "\n"


def measure(soma):
    work = tempfile.mkdtemp(prefix="soma_calc_")
    try:
        path = os.path.join(work, "calc.cell")
        open(path, "w", encoding="utf-8").write(program())
        env = dict(os.environ, NO_COLOR="1")
        chk = subprocess.run([soma, "check", "calc.cell"], cwd=work, env=env, capture_output=True, text=True)
        errors = [l for l in (chk.stdout + chk.stderr).splitlines() if l.startswith("error")]
        if errors:
            sys.exit("the generated program does not check:\n" + "\n".join(errors[:8]))
        rows = []
        for k, (section, rule, params, expr, native, known) in enumerate(ROWS):
            got = {}
            if native is None:
                # a rule that `soma check` holds: the program is refused, with this code
                decl = ", ".join(p.split("=")[0].strip() for p in params.split(", "))
                open(os.path.join(work, "one.cell"), "w", encoding="utf-8").write(f"cell One {{\n    on f({decl}) {{ return {expr} }}\n}}\n")
                c = subprocess.run([soma, "check", "one.cell"], cwd=work, env=env, capture_output=True, text=True)
                codes = [l.split("code:")[1].strip() for l in (c.stdout + c.stderr).splitlines() if "= code:" in l]
                rows.append((section, rule, params, expr, f"refused by soma check ({codes[0]})" if c.returncode != 0 and codes else "ACCEPTED by soma check", None, known))
                continue
            for eng in (["i", "n"] if native else ["i"]):
                r = subprocess.run([soma, "run", "calc.cell", f"show_{eng}{k}"], cwd=work, env=env, capture_output=True, text=True, timeout=600)
                lines = [l for l in r.stdout.splitlines() if l.strip() and not l.startswith("[native]")]
                got[eng] = lines[-1].strip() if lines and r.returncode == 0 else "DID NOT RUN: " + (r.stdout + r.stderr).strip()[-200:]
            rows.append((section, rule, params, expr, got.get("i"), got.get("n"), known))
        return rows
    finally:
        shutil.rmtree(work, ignore_errors=True)


def render(rows):
    out = ["# The rules of computation", "",
           "> GENERATED by `tools/calc_table.py` from what the engines answer — do not edit by hand.",
           "> `python3 tools/calc_table.py --check` fails when this file is not what they say.", "",
           "One expression per rule, evaluated by the reference engine (the interpreter) and, where the",
           "native vocabulary can say it, by a `[native]` handler. An answer is the value as JSON and its",
           "type, or the kind of the error. Where the two engines are given, they agree — except the rows",
           "marked **differs**, which are divergences this table names and explains.", ""]
    section = None
    for sec, rule, params, expr, i, n, known in rows:
        if sec != section:
            section = sec
            out += [f"## {sec}", "", "| Rule | Expression, with | Reference engine | Native |", "|---|---|---|---|"]
        cell = lambda t: t.replace("|", "\\|")
        native = "—" if n is None else ("same" if n == i else f"**differs**: `{cell(n)}`")
        out.append(f"| {cell(rule)} | `{cell(expr)}`, {cell(params)} | `{cell(i)}` | {native} |")
        if n is not None and n != i and known:
            out.append(f"| | *why:* {cell(known)} | | |")
    agree = sum(1 for r in rows if r[5] is not None and r[5] == r[4])
    both = sum(1 for r in rows if r[5] is not None)
    out += ["", f"{len(rows)} rules; {both} evaluated by both engines, {agree} of them the same, {both - agree} named divergence{'s' if both - agree != 1 else ''}.", ""]
    return "\n".join(out)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--soma", default=os.environ.get("SOMA", "soma"))
    ap.add_argument("--check", action="store_true")
    args = ap.parse_args()
    soma = os.path.abspath(args.soma) if os.sep in args.soma else args.soma
    rows = measure(soma)
    problems = []
    for sec, rule, params, expr, i, n, known in rows:
        if i.startswith("DID NOT RUN") or (n or "").startswith("DID NOT RUN"):
            problems.append(f"{expr}: {i if i.startswith('DID') else n}")
        elif n is not None and n != i and not known:
            problems.append(f"{expr} with {params}: the reference engine answers `{i}`, native `{n}` — an unnamed divergence")
        elif n is not None and n == i and known:
            problems.append(f"{expr}: named as a divergence, and the engines agree (`{i}`) — remove the note")
    text = render(rows)
    if args.check:
        have = open(OUT, encoding="utf-8").read() if os.path.exists(OUT) else ""
        if have != text:
            problems.append(f"{os.path.relpath(OUT, ROOT)} is not what the engines say — run tools/calc_table.py")
    else:
        open(OUT, "w", encoding="utf-8").write(text)
        print(f"wrote {os.path.relpath(OUT, ROOT)}")
    for p in problems:
        print("FAIL", p)
    print(text.splitlines()[-1] if not problems else f"{len(problems)} problem(s)")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
