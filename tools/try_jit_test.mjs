// The `[native]` handlers compiled to WebAssembly (compiler/src/codegen/
// wasm_jit.rs) against the interpreter: every call below is run twice on the
// browser build — compiled, and with SOMA_JIT=0 — and must print the same
// thing and exit the same way. It also checks WHICH handlers were compiled
// and which calls were handed back to the interpreter, so that a green run
// is not the interpreter compared with itself.
//
//   node tools/try_jit_test.mjs [path/to/soma.wasm]
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { MemFS, run } from "../site/try/wasi.js";

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const module = new WebAssembly.Module(fs.readFileSync(process.argv[2] ?? path.join(root, "site/try/soma.wasm")));

function soma(code, args, jit) {
  const out = [], err = [];
  const r = run(module, {
    args: ["soma", ...args],
    env: { SOMA_INNER: "1", NO_COLOR: "1", HOME: "/", SOMA_JIT: jit },
    fs: new MemFS({ "/main.cell": code }),
    out: (fd, b) => (fd === 1 ? out : err).push(Buffer.from(b)),
  });
  const stderr = Buffer.concat(err).toString("utf8");
  return {
    code: r.code, trap: r.trap, stdout: Buffer.concat(out).toString("utf8"),
    stderr: stderr.split("\n").filter((l) => !l.startsWith("[jit]")).join("\n"),
    compiled: [...stderr.matchAll(/^\[jit\] compiled \w+\.(\w+)$/gm)].map((m) => m[1]).sort(),
    handedBack: /^\[jit\] \w+: back to the interpreter$/m.test(stderr),
  };
}

const MAX = "9223372036854775807", MIN = "-9223372036854775808";
// [what, program, compiled handlers expected, [[call, handed back to the interpreter?], …]]
const cases = [
  ["arithmetic at the edge of 64 bits", `cell A {
    on add(a: Int, b: Int) [native] { return a + b }
    on sub(a: Int, b: Int) [native] { return a - b }
    on mul(a: Int, b: Int) [native] { return a * b }
    on div(a: Int, b: Int) [native] { return a / b }
    on rem(a: Int, b: Int) [native] { return a % b }
    on quo(a: Int, b: Int) [native] { return idiv(a, b) }
    on neg(a: Int) [native] { return -a }
    on mag(a: Int) [native] { return abs(a) }
    on lo(a: Int, b: Int) [native] { return min(a, b) }
    on hi(a: Int, b: Int) [native] { return max(a, b) }
}`, ["add", "div", "hi", "lo", "mag", "mul", "neg", "quo", "rem", "sub"], [
    ["add 2 3", false], [`add ${MAX} 1`, true], [`add ${MIN} -1`, true], [`add ${MAX} ${MIN}`, false],
    ["sub 2 3", false], [`sub ${MIN} 1`, true], [`sub ${MAX} -1`, true], [`sub -1 ${MIN}`, false], [`sub 0 ${MIN}`, true],
    ["mul 7 -6", false], ["mul 3037000500 3037000499", false], ["mul 3037000500 3037000500", true], ["mul 4294967296 2147483648", true],
    [`mul ${MIN} -1`, true], [`mul -1 ${MIN}`, true], [`mul ${MIN} 1`, false], [`mul 0 ${MIN}`, false], [`mul ${MAX} 2`, true], ["mul -4294967296 2147483648", false],
    ["div 12 4", false], ["div 7 2", true], ["div -7 2", true], ["div 7 0", true], [`div ${MIN} -1`, true], ["div -12 4", false],
    ["rem 7 3", false], ["rem -7 3", false], ["rem 7 -3", false], ["rem -7 -3", false], ["rem 7 0", true], [`rem ${MIN} -1`, false],
    ["quo 7 2", false], ["quo -7 2", false], ["quo 7 -2", false], ["quo 7 0", true], [`quo ${MIN} -1`, true],
    ["neg 5", false], [`neg ${MIN}`, true], ["mag -5", false], ["mag 5", false], [`mag ${MIN}`, true],
    ["lo 3 -4", false], ["hi 3 -4", false], ["lo 5 5", false],
  ]],
  ["bits", `cell B {
    on and(a: Int, b: Int) [native] { return band(a, b) }
    on or(a: Int, b: Int) [native] { return bor(a, b) }
    on xor(a: Int, b: Int) [native] { return bxor(a, b) }
    on not(a: Int) [native] { return bnot(a) }
    on up(a: Int, b: Int) [native] { return shl(a, b) }
    on down(a: Int, b: Int) [native] { return shr(a, b) }
    on lowest(a: Int) [native] { return band(a, -a) }
    on place(all: Int, cols: Int, left: Int, right: Int) [native] {
        if cols == all { return 1 }
        let free = band(all, bnot(bor(cols, bor(left, right))))
        let count = 0
        while free != 0 {
            let bit = band(free, -free)
            free = free - bit
            count = count + place(all, cols + bit, shl(left + bit, 1), shr(right + bit, 1))
        }
        return count
    }
    on queens(n: Int) [native] { return place(shl(1, n) - 1, 0, 0, 0) }
}`, ["and", "down", "lowest", "not", "or", "place", "queens", "up", "xor"], [
    ["and 12 10", false], ["and -1 255", false], [`and ${MIN} -1`, false], ["or 12 10", false], ["or -8 3", false], ["xor 12 10", false], [`xor ${MAX} -1`, false],
    ["not 0", false], ["not -1", false], [`not ${MAX}`, false], [`not ${MIN}`, false],
    ["up 1 10", false], ["up 1 62", false], ["up 1 63", true], ["up 1 64", true], ["up 1 200", true], ["up -1 63", false], ["up -1 64", true], ["up 3 62", true],
    ["up 5 0", false], ["up 0 63", false], ["up 1 -1", true], [`up ${MAX} 1`, true], ["up -5 3", false],
    ["down 1024 3", false], ["down -1024 3", false], ["down -1 63", false], ["down 5 64", true], ["down -5 64", true], ["down 5 -1", true], [`down ${MIN} 63`, false], ["down 7 0", false],
    ["lowest 12", false], ["lowest 0", false], [`lowest ${MIN}`, true],
    ["queens 6", false], ["queens 8", false], ["queens 1", false],
  ]],
  ["control flow", `cell C {
    on collatz(n: Int) [native] {
        let total = 0
        let i = 1
        while i <= n {
            let x = i
            while x != 1 {
                if x % 2 == 0 { x = idiv(x, 2) } else { x = 3 * x + 1 }
                total = total + 1
            }
            i = i + 1
        }
        return total
    }
    on skip(n: Int) [native] {
        let s = 0
        let i = 0
        while true {
            i = i + 1
            if i > n { break }
            if i % 3 == 0 { continue }
            if i % 5 == 0 { if i % 2 == 0 { continue } }
            s = s + i
        }
        return s
    }
    on pick(a: Int, b: Int, first: Bool) [native] {
        let v = b
        if first { v = a }
        return v * 2
    }
    on guard(a: Int, b: Int) [native] { return b != 0 && a % b == 0 }
    on either(a: Int, b: Int) [native] { return b == 0 || a % b == 0 }
    on same(p: Bool, q: Bool) [native] { return p == q || !p }
    on sign(x: Int) [native] {
        if x > 0 { return 1 } else if x < 0 { return -1 }
        return 0
    }
}`, ["collatz", "either", "guard", "pick", "same", "sign", "skip"], [
    ["collatz 3000", false], ["skip 100", false], ["skip 0", false], ["pick 3 4 true", false], ["pick 3 4 false", false],
    ["guard 6 0", false], ["guard 6 3", false], ["guard 7 3", false], ["either 6 0", false], ["either 7 3", false],
    ["same true false", false], ["same false false", false], ["sign 9", false], ["sign -9", false], ["sign 0", false],
  ]],
  ["recursion, and the depth the interpreter allows", `cell R {
    on fib(n: Int) [native] {
        if n < 2 { return n }
        return fib(n - 1) + fib(n - 2)
    }
    on even(n: Int) [native] {
        if n == 0 { return true }
        return odd(n - 1)
    }
    on odd(n: Int) [native] {
        if n == 0 { return false }
        return even(n - 1)
    }
    on down(n: Int) [native] {
        if n == 0 { return 0 }
        return 1 + down(n - 1)
    }
    on big(n: Int) [native] {
        if n == 0 { return 1 }
        return n * big(n - 1)
    }
}`, ["big", "down", "even", "fib", "odd"], [
    ["fib 24", false], ["even 10", false], ["even 7", false], ["odd 7", false],
    ["down 100", false], ["down 500", false], ["down 511", false], ["down 512", true], ["down 600", true],
    ["big 20", false], ["big 21", true], ["big 30", true],
  ]],
  ["a declared loop bound overrun is the interpreter's refusal", `cell Q {
    on bounded(n: Int) [native] {
        let i = 0
        while [loop_bound(10)] i < n { i = i + 1 }
        return i
    }
}`, ["bounded"], [["bounded 10", false], ["bounded 11", true], ["bounded 0", false]]],
  ["what is not compiled stays interpreted, with its callers", `cell N {
    memory { seen: Map<String, Int> [persistent] }
    on text(n: Int) [native] { return to_string(n * 2) }
    on ratio(a: Float, b: Float) [native] { return a / b }
    on mixed(n: Int) [native] { return n * 1.5 }
    on calls_text(n: Int) [native] { return len(text(n)) }
    on shadow(n: Int) [native] {
        let seen = n + 1
        return seen
    }
    on twice(n: Int) [native] {
        let x = n
        if n > 0 { let y = x * 2  x = y }
        return x
    }
    on rebind(n: Int) [native] {
        let x = n
        if n > 0 { let x = 5 }
        return x
    }
    on fine(n: Int) [native] { return n * n }
}`, ["fine", "twice"], [
    ["text 4", false], ["ratio 1.0 4.0", false], ["mixed 3", false], ["calls_text 50", false],
    ["shadow 3", false], ["twice 4", false], ["twice -4", false], ["rebind 3", false], ["fine 9", false], ["fine 2.5", false], ["fine 3037000500", true],
  ]],
  ["a face fixes the return type", `cell F {
    face {
        signal ok(n: Int) -> Int
        signal flag(n: Int) -> Bool
        signal wrong(n: Int) -> Bool
    }
    on ok(n: Int) [native] { return n + 1 }
    on flag(n: Int) [native] { return n > 0 }
    on wrong(n: Int) [native] { return n + 1 }
}`, ["flag", "ok"], [["ok 1", false], ["flag 1", false], ["flag -1", false], ["wrong 1", false]]],
];

let failed = 0, calls = 0;
const bad = (what) => { failed++; console.log("FAIL " + what); };
for (const [what, code, expected, runs] of cases) {
  for (const [line, handedBack] of runs) {
    const args = ["run", "main.cell", ...line.split(" ")];
    const jit = soma(code, args, "trace"), plain = soma(code, args, "0");
    calls++;
    if (jit.trap || plain.trap) bad(`${what}: ${line}: trap ${jit.trap ?? plain.trap}`);
    else if (jit.code !== plain.code || jit.stdout !== plain.stdout || jit.stderr !== plain.stderr)
      bad(`${what}: ${line}\n  compiled   : exit ${jit.code} ${JSON.stringify(jit.stdout + jit.stderr)}\n  interpreted: exit ${plain.code} ${JSON.stringify(plain.stdout + plain.stderr)}`);
    else if (jit.compiled.join() !== expected.join()) bad(`${what}: compiled [${jit.compiled}], expected [${expected}]`);
    else if (jit.handedBack !== handedBack) bad(`${what}: ${line}: ${jit.handedBack ? "handed back to the interpreter" : "answered by compiled code"}, expected the other (${JSON.stringify(jit.stdout + jit.stderr)})`);
    else if (process.env.SHOW) console.log(`ok   ${line.padEnd(44)} ${handedBack ? "interpreter" : "compiled   "} ${JSON.stringify((jit.stdout + jit.stderr).trim().slice(0, 70))}`);
  }
}
// under `soma test`, too
const tested = `cell T {
    on fib(n: Int) [native] {
        if n < 2 { return n }
        return fib(n - 1) + fib(n - 2)
    }
}
cell test TTests {
    rules {
        assert fib(20) == 6765
        assert fib(1) == 1
    }
}`;
for (const mode of ["trace", "0"]) {
  const r = soma(tested, ["test", "main.cell"], mode);
  calls++;
  if (r.code !== 0 || !r.stdout.includes("2 passed, 0 failed")) bad(`soma test (SOMA_JIT=${mode}): exit ${r.code} ${r.stdout}${r.stderr}`);
  if (mode === "trace" && r.compiled.join() !== "fib") bad(`soma test: compiled [${r.compiled}]`);
}
console.log(failed ? `${failed} of ${calls} calls differ` : `${calls} calls: compiled and interpreted agree`);
process.exit(failed ? 1 : 0);
