# Zero Bootstrapping

`bootstrap/compiler.zero` is the first **self-hosted compiler subset of Zero**, written in Zero itself.
It is compiled by the Rust-hosted `zero` compiler (stage 1), then recompiles its own source into a new
compiler (stage 2), which again produces the exact same LLVM IR (stage 3) — the classic bootstrap fixpoint:

```text
stage1.ll  (Rust zero's LLVM backend compiles compiler.zero)
   │  clang
   ▼
stage1.exe ── compiles compiler.zero ──▶ stage2.ll
   │  clang
   ▼
stage2.exe ── compiles compiler.zero ──▶ stage3.ll
stage2.ll == stage3.ll  ✅
```

## Architecture

`bootstrap/compiler.zero` is intentionally a single self-contained file (so it does not need header
loading yet) with three layers:

1. **Lexer** — byte-oriented tokenizer with line/column tracking, `//` comments, UTF-8 tolerant
   strings, escape decoding, and position metadata for indentation blocks.
2. **Parser** — recursive-descent statements + precedence-climbing expressions. The AST is stored
   in plain dynamic lists (no structs yet): `[kind, field, ...]`.
3. **LLVM IR emitter** — builds textual LLVM IR (opaque pointers, LLVM 15+) with
   `StringBuilder`s and calls the C runtime (`crates/zeroc-llvm/src/runtime.c`) for boxed `ZVal`
   operations, `print`, lists, file I/O and CLI arguments.

The compiler source uses `import boot`, a runtime-only standard header registered by
`zeroc-scope`/`zeroc-import`, and implemented by the LLVM backend with these builtins:

- CLI / files: `argCount()`, `argAt(i)`, `readFile(path)`, `writeFile(path, text)`, `eprint(text)`, `exitProcess(code)`
- Dynamic lists (integer handles): `listNew()`, `listPush(l, v)`, `listLen(l)`, `listGet(l, i)`, `listSet(l, i, v)`, `listPop(l)`
- String builders (integer handles): `sbNew()`, `sbAppend(sb, s)`, `sbAppendInt(sb, n)`, `sbFinish(sb)`
- Strings / UTF-8: `strLen`, `strCharAt`, `strSubstr`, `strIndexOf`, `charCodeAt`, `chr`, `byteLen`, `byteAt`, `byteSubstr`

`func main()` is called from a generated C-ABI wrapper that first stores `argc`/`argv` via
`zero_set_args`, so stage-2 can read its input/output filenames.

## Supported subset (current milestone)

- `import` lines are accepted and ignored (headers are not loaded yet).
- Functions: `func name(a, b): { ... }` or single-expression bodies; optional `<type>` / `-> type`
  annotations are parsed and ignored.
- Statements: assignment, expression statement, `return`, `if` / `else`, `while`,
  `for i in a..b` / `a..=b`, `break`, `continue`.
- Expressions: integer / string / boolean / `NULL` literals, identifiers, calls, unary `-` / `!`,
  arithmetic `+ - * / %`, comparisons, short-circuit `and` / `or`, parentheses.
- Builtins: `print(...)` and the `boot` runtime listed above.
- Entry point: **must define `func main()` with zero parameters** (the current bootstrap source
  uses this form; top-level statements are not yet supported).
- Everything is dynamically boxed (`ZVal`) in generated code; integer fast paths are not emitted
  by the self-hosted emitter yet.
- Not yet implemented: floats, `else_if`, `each`, `switch`, `try` / `catch`, user std headers,
  top-level entry statements, `call_rust` / `lowlevel`, and the Rust backend for `import boot`.

## Run it yourself

Requirements: the Rust toolchain, a built `zero` binary and `clang` available on `PATH`.
(On Windows use `zero.exe`, `compiler.exe`, etc.; on Unix add `-lm` when invoking clang.)

```bash
cargo build --release --bin zero

# stage 1: Rust-hosted zero compiles the bootstrap compiler (writes compiler.ll + stage1)
./target/release/zero bootstrap/compiler.zero -o bootstrap/stage1

# stage 2: the bootstrap compiler compiles its own source
./bootstrap/stage1 bootstrap/compiler.zero bootstrap/stage2.ll
clang -O2 bootstrap/stage2.ll crates/zeroc-llvm/src/runtime.c -lm -o bootstrap/stage2

# stage 3: check the fixpoint (stage2.ll and stage3.ll must be byte-identical)
./bootstrap/stage2 bootstrap/compiler.zero bootstrap/stage3.ll
cmp bootstrap/stage2.ll bootstrap/stage3.ll

# compile a sample with the self-hosted compiler
./bootstrap/stage2 bootstrap/examples/hello.zero bootstrap/hello.ll
clang -O2 bootstrap/hello.ll crates/zeroc-llvm/src/runtime.c -lm -o bootstrap/hello
./bootstrap/hello        # Hello, Zero! sum=45
```

On Windows use `zero.exe` / `stage1.exe` / `stage2.exe` and drop `-lm` (MSVC CRT includes math).
Plain `clang` links the generated IR without requiring `lld`. The repository test suite covers
this automatically:

```bash
cargo test -p zeroc-llvm --test selfhost
```

## Roadmap to full self-hosting

1. Cover the remaining syntax (`else_if`, `each`, `switch`, `try` / `catch`, top-level entry).
2. Load headers and relative imports in the bootstrap parser so it can consume the standard library.
3. Add diagnostics with source spans and exit codes matching the Rust-hosted compiler.
4. Teach the emitter the integer fast paths and `-o1/-o2/-o3` behavior.
5. Reach feature parity so the self-hosted compiler can replace `zero` for normal builds, while
   keeping the Rust-hosted implementation as the bootstrap seed and the Rust backend for
   `call_rust` / `win` / `network` / `server` features.
