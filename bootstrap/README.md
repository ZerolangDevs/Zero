# Zero Bootstrapping

`bootstrap/compiler.zero` is a **self-hosted Zero compiler for the complete LLVM-backend language**,
written in Zero itself. The Rust-hosted `zero` compiler builds stage 1; stage 1 compiles its own
source into stage-2 LLVM IR, `clang` links stage 2 against `runtime.c`, and stage 2 compiles the same
source again. Stage-2 and stage-3 IR are byte-identical — the classic bootstrap fixpoint:

```text
compiler.zero ── Rust zero (LLVM backend) ──▶ stage1
stage1 ── compiles compiler.zero ──▶ stage2.ll ── clang + runtime.c ──▶ stage2
stage2 ── compiles compiler.zero ──▶ stage3.ll
stage2.ll == stage3.ll  ✅
```

The same self-hosted compiler also compiles `bootstrap/examples/tour.zero` (standard headers,
ranges, `each`, `switch`, `else_if`, floats, `const`, path join), `bootstrap/examples/lists.zero`
(first-class lists, multidimensional indexing, stable Timsort), all LLVM-capable programs in
`examples/`, and — through the fixpoint test — itself.

## Architecture

`bootstrap/compiler.zero` is intentionally a single self-contained file:

1. **Lexer** — byte-oriented tokenizer with line/column tracking, `//` comments, UTF-8 tolerant
   strings, escape decoding, integers, decimal floats and the `+<path>` operator.
2. **Parser** — indentation-aware recursive-descent statements plus precedence-climbing
   expressions. `list x` creates an empty list, `x[i]` reads, and `x[i] = value` /
   `+=` / `-=` / `*=` writes (including multidimensional `x[i][j]`). The AST itself is
   stored in plain dynamic lists: `[kind, field, ...]`.
3. **Header loader** — resolves `import` recursively: builtins (`control` / `boot` / `io`),
   the Zero standard headers (`math` / `strings` / `sys` / `sleep`), and relative `.zh` / `.zero`
   headers, with include deduplication. `lowlevel_*` runtime names are bound directly to `runtime.c`.
4. **Emitter & checks** — builds textual LLVM IR with `StringBuilder`s; enforces `const`,
   block/loop-variable scoping and function existence/arity, and emits `zero_check_type` for typed
   parameters / return values. Rust-backend-only constructs report a clear "needs the Rust backend"
   error.

The compiler uses `import boot`, a runtime-only standard header registered by
`zeroc-scope` / `zeroc-import` and implemented by the LLVM backend:

- CLI / files / paths: `argCount()`, `argAt(i)`, `readFile`, `writeFile`, `eprint`, `exitProcess`,
  `env`, `fileExists`, `currentDir`, `pathJoin`, `formatPath`, `userPath`, `runCommand`
- First-class lists: `list x`, `x[i]`, nested `x[i][j]`, `sort` (stable Timsort),
  `listLen`, `listPop`; legacy `listNew` / `listPush` / `listGet` / `listSet` aliases
  share the same `ZV_LIST` handle. Maps: `mapNew` / `mapSet` / `mapGet` / `mapHas` /
  `mapDel` / `mapLen`
- String builders: `sbNew`, `sbAppend`, `sbAppendInt`, `sbFinish`
- Strings / UTF-8 / bytes: `strLen`, `strCharAt`, `strSubstr`, `strIndexOf`, `strContains`,
  `strStartsWith`, `strEndsWith`, `strTrim`, `strUpper`, `strLower`, `strReplace`, `strRepeat`,
  `strReverse`, `strCount`, `charCodeAt`, `chr`, `byteLen`, `byteAt`, `byteSubstr`

All `runtime.c` low-level math / string / sys / sleep functions (`zadd` … `zsleep`) are bound
directly by the emitter for the Zero `.zh` standard headers.

## Supported language (complete LLVM-backend coverage)

- **Entry point**: top-level statements, or zero-argument `func main()` (not both).
- **Functions**: `func name(a, b): { ... }` or single-expression bodies; optional `<type>` /
  `-> type` annotations (`int` / `float` / `string` / `bool` / `any`), with runtime type checks
  emitted for typed parameters and returns.
- **Variables & lists**: dynamic assignment, compound `+=` / `-=` / `*=`, `<const>`
  declarations (reassignment rejected), lexical block and loop-variable shadowing;
  `list x` declarations, automatic list extension, nested auto-created sublists,
  `sort` via stable Timsort, `listLen` and `listPop`.
- **Control flow**: `if` / `else_if` / `else`, `while`, `for i in a..b` / `a..=b`, fluent ranges
  `from(...).to(...).step(...)` (calls in any order, `from` default 0, `step` default 1), `each`
  over int ranges and strings, `switch` / `case` / `default`, `break`, `continue`, `return`,
  `scope highlevel { ... }`.
- **Expressions**: integer, float, string (escapes), boolean and `NULL` literals; identifiers;
  calls; unary `-` / `!`; `+ - * / %`; comparisons; short-circuit `and` / `or`; parentheses;
  `type_to<int|float|string|bool>(x)`; the `+<path>` path-join operator.
- **I/O & std headers**: `print`, `input`, `input_s`; `import math` / `strings` / `sys` / `sleep`
  load the real `std/*.zh` headers; relative `.zh` headers are loaded recursively.
- **Errors caught by the self-hosted compiler**: import gates (`io`, `boot`, `control`, `sys`),
  duplicate functions, static literal argument/return types, unknown variable/function or wrong
  arity, `const` reassignment, `step(0)`, unknown type, missing headers/entry, path-normalized
  include deduplication, and runtime type mismatches (through `zero_check_type`). Compile-time
  diagnostics use the same `file:line:column` + source line + caret layout as the Rust-hosted
  compiler and follow the same locale by default (the `locale()` boot builtin reads the resolved
  locale; `ZERO_LANG` works for manual clang builds).
- **Not supported by design in LLVM IR** (report "needs the Rust backend"): `try` / `catch`,
  `io` streams (`set_stream` / `streaming` / `stop_streaming`), `call_rust` / `scope lowlevel`,
  and `win` / `network` / `server`.
- **Stability limits**: 4 MiB source, 100,000 tokens, 24 nested expressions / 128 nodes, 32
  nested statements, 64 `else_if` branches, and 32 nested / 128 total imports. Limit violations
  produce ordinary diagnostics rather than crashing the compiler.
- **Still pending for a drop-in replacement**: built-in driver (invoke `clang` / `rustc` /
  `cargo`, `-o1..-o3`, `--target`, `-llvm`, `-rust`, `-wasm`), structured `errors = [...]` /
  `-errors` / `fmt`, Rust-backend code generation for the Rust-only constructs above, and the
  Rust-hosted emitter's integer fast paths.
- Generated code is dynamically boxed (`ZVal`); the self-hosted emitter does not yet emit the
  integer unboxing fast paths.

## Run it yourself

Requirements: Rust toolchain, a built `zero` binary, and `clang` on `PATH`.

```bash
cargo build --release --bin zero

# stage 1: Rust-hosted zero builds the self-hosted compiler
./target/release/zero bootstrap/compiler.zero -o bootstrap/stage1

# stage 2: stage 1 compiles its own source
./bootstrap/stage1 bootstrap/compiler.zero bootstrap/stage2.ll
clang -O2 -ffunction-sections -fdata-sections \
  bootstrap/stage2.ll crates/zeroc-llvm/src/runtime.c \
  -Wl,--gc-sections -lm -o bootstrap/stage2

# stage 3: check the fixpoint (must be byte-identical)
./bootstrap/stage2 bootstrap/compiler.zero bootstrap/stage3.ll
cmp bootstrap/stage2.ll bootstrap/stage3.ll

# feature tour (std headers, ranges, each, switch, else_if, floats, const, path join)
./bootstrap/stage2 bootstrap/examples/tour.zero bootstrap/tour.ll
clang -O2 -ffunction-sections -fdata-sections \
  bootstrap/tour.ll crates/zeroc-llvm/src/runtime.c \
  -Wl,--gc-sections -lm -o bootstrap/tour
./bootstrap/tour
```

On Windows use `zero.exe` / `stage1.exe` / `stage2.exe`, replace
`-Wl,--gc-sections` with `-Wl,/OPT:REF`, and drop `-lm` (the MSVC CRT provides math).
On macOS replace it with `-Wl,-dead_strip`. The section flags plus linker garbage collection
drop unused runtime helpers and their embedded strings from each executable; besides shrinking
output, this reduces heuristic antivirus false positives on small programs. Code signing remains
the reliable long-term fix for distribution. Set `ZERO_STD` if the compiler is run outside the
repository layout.

The repository test suite covers the fixpoint, the `hello.zero` sample, `tour.zero`, relative
`.zh` header loading and `const` rejection automatically:

```bash
cargo test -p zeroc-llvm --test selfhost
```

## From self-hosting to a drop-in compiler

1. **Rust-backend output**: emit Rust source (or an equivalent backend) for `try` / `catch`,
   streams, `call_rust` / `lowlevel`, and `win` / `network` / `server`.
2. **Driver & CLI**: native builds by invoking `clang`, `-llvm` / `-rust` / `-wasm`, `-o`, the
   `-o1`/`-o2`/`-o3` tiers and `--target`.
3. **Diagnostics**: full static scope/type checking with the `errors = [...]` /
   `<name>.scope = [line.index, ...]` format, plus `-errors` and `fmt`.
4. **Optimizations**: emit the integer unboxing fast paths, LTO runtime and reduced binary size
   from the self-hosted emitter.
5. **Replace the Rust host** once the self-hosted compiler passes parity across the example/test
   corpus; keep the Rust implementation as the bootstrap seed.
