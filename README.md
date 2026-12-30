# Zero

[English](README.md) | [中文](README.zh-CN.md)

A modern programming language for people who need to program easily and quickly

> **⚠️ WARNING — EXTREMELY EARLY STAGE**
>
> Zero is in very early development. The language, the compiler and the
> generated code are **unstable and should not be considered safe or
> production-ready**. Expect breaking changes at any time, and do not rely
> on it for anything important yet.

## Hello, Zero

```zero
// examples/hello_zero.zero
import io

func greetUser(name<string>): {
    print("Hello, {}!\n", name)
}

// No `main`: top-level statements are the entry point.
version = "0.3"
greetUser("Zero")
print("Zero v{}\n", version)
print("1 + 2 * 3 = {}\n", 1 + 2 * 3)
```

```bash
cargo run --release -- examples/hello_zero.zero
./hello_zero                   # Windows: hello_zero.exe
```

Output:

```
Hello, Zero!
Zero v0.3
1 + 2 * 3 = 7
```

## What it is

Zero is a small, dynamic, **untyped-by-default** language. By default it
lowers to LLVM IR and is compiled to a native binary with `clang`; programs
that use Rust-specific features fall back to generating Rust source for
`rustc`. It is a
"low-level framework" for a language: you get the ease of a scripting
language most of the time, and the ability to dive down into raw Rust or
the OS whenever you need it.

- **No `main` function** — top-level statements are the program entry
  point (Python-style scripts).
- **Dynamic variables** — `name = value` creates or overwrites a variable;
  no type annotations required (`name = value<const>` makes it immutable).
  Assignment updates the nearest existing binding across scopes (so loops
  can accumulate), creating a new variable only when none exists.
- **Lists & sorting** — `list xs` creates an empty list; `xs[i] = value`
  auto-extends on write, nested `xs[i][j] = value` auto-creates missing
  sublists, out-of-range reads return `NULL`, and `xs[i] += n` / `-=` / `*=`
  mutate in place. `sort(xs)` performs an in-place stable **Timsort**;
  `listLen(xs)` and `listPop(xs)` are core helpers. Lists are shared handles,
  so passing one to a function lets the callee mutate the caller's list.
- **Scope mechanism** — default `highlevel` scope, explicit `scope highlevel
  { ... }` / `scope lowlevel { ... }` blocks, and raw Rust via `call_rust`.
- **Three built-in low-level hooks**:
  - `call_rust("...")` — inline raw Rust in a low-level scope
  - `call_sys("command")` — run a system command (shell/file aware)
  - `import header` — include `.zh` (compiled) / `.rs` (raw) headers;
    third-party libraries resolve from the `third_party/` directory
- **Operators & expressions** — arithmetic (Int and Float), comparison,
  logical `and`/`or` (short-circuiting), unary `-`/`!`, parentheses, boolean
  literals, and the `NULL` value.
- **Types & conversion** — parameters and return values may be typed
  (`int` / `float` / `string` / `bool`) or left dynamic, and
  `type_to<int>(x)` converts any value explicitly (`type_to<float>`,
  `type_to<string>`, `type_to<bool>` too).
- **`func` keyword** — `func add(a<int>, b<int>) -> int: a + b`.
- **Compound assignment** — `+=` / `-=` / `*=` update an existing variable.
- **Standard library `io`** — `print`, `input_s`, `input`, `set_stream`,
  plus `streaming(from, to)` / `stop_streaming(from, to)` to bridge two
  streams (`"shell"`, `"net"`, or a file path) in the background. Built on
  the `io -> stream_io -> stream` dependency chain (shell / file / net
  streams).
- **Standard library `math`** — two headers: `lowlevel_math` (raw Rust,
  basic operations `zadd` / `zsub` / `zmul` / `zdiv` / `zrem` / `zneg`) and
  `math` (written in Zero, built on `lowlevel_math`) providing advanced
  functions: `abs`, `sign`, `max`, `min`, `clamp`, `pow`, `factorial`,
  `gcd`, `lcm`, `is_even`, `is_odd`, `digit_sum`, plus float helpers
  `sqrt` / `floor` / `ceil` / `round`.
- **Standard library `strings`** — two headers: `lowlevel_strings` (raw
  Rust: `zlen` / `zupper` / `zlower` / `ztrim` / `zcontains` / ...) and
  `strings` (written in Zero) providing `len`, `upper`, `lower`, `trim`,
  `contains`, `startswith`, `endswith`, `char_at`, `substr`, `replace`,
  `repeat`, `reverse`, `index_of`, `count`, `is_empty`, plus `capitalize`,
  `count_words`, `is_palindrome`, `truncate`, `remove_spaces`.
- **Standard library `sys`** — OS interaction (`import sys`): the
  `path1 +<path> path2` path-join operator, `userPath()` (home directory),
  `formatPath(path)` path normalization, and `taskkill(target)` (by image
  name or PID), built on `sys -> lowlevel_sys`.
- **Standard library `network`** — networking (`import network`), all
  behind the `net.*` namespace: raw TCP `net.connect(host, port)` /
  `net.send(data)` / `net.recv()` / `net.close()`, plus a cross-platform
  HTTP client supporting both `http://` and `https://` (TLS via rustls /
  `ureq`): `net.get(url)`, `net.post(url, data)`, `net.put(url, data)`,
  `net.delete(url)`, `net.download(url, file)`, and the generic
  `net.httpRequest(method, url, data)`. Built on
  `network -> network_stream -> stream`; combine with `io.streaming` to pipe
  data to/from files or the terminal. Programs using `network` are compiled
  as a Cargo project with the `ureq` dependency (Windows / Linux / macOS).
- **Standard library `server`** — HTTP server (`import server`), `net.*`
  style: register routes with `server.get/post/put/delete(path, handler)` or
  the generic `server.request(method, path, handler)`, then block on
  `server.start(port)`. Path parameters use `{name}` (matching `print`
  format): `/user/{id}`. Handlers take no arguments or `(method, path,
  body)`; inside a handler `server.query(key)`, `server.header(name)` and
  `server.param(key)` access the current request. Built on
  `server -> lowlevel_server`, a pure `std::net` HTTP/1.1 server (one thread
  per connection).
- **Window library `win`** — native GUI (`import win`, cross-platform):
  built on **Slint** with the **Material Design** style. Create a window
  with `name<win> = { x=..., y=..., size=... }`, drive it with
  `win.update()`, and manage controls with `win.add.button/text/input/
  select/selects/switch/slider/checkbox/spinbox/textedit/progress/group(...)`
  (named args `x` / `y` / `size` / `id` / `items` / `onclick`, and
  `into=(var)` for inputs) plus `win.<id>.del()` / `win.<id>.update(...)`.
  `zeroc --build` compiles such programs as a Cargo project with Slint.
- **Control flow (`import control`)** — `if` / `else_if` / `else`,
  `while`, `for x in a..b`, `each x in ...`, `switch`, `try` / `catch`,
  and `break` / `continue` inside loops. Ranges can also be written fluently
  as `for i in from(x).to(y).step(s)` — the calls are order-free, `from`
  defaults to 0 and `step` to 1, and the end is exclusive. Bodies start with
  `:` and accept a `{ ... }` block, a single statement, or an indented block
  with no braces at all.
- **Standard library `sleep`** — `import sleep` provides `sleep(ms)` to
  pause for a given number of milliseconds.

## Control flow

```zero
// examples/control_demo.zero
import io
import control

sum = 0
for i in 1..5:                  // Python-style: ':' + indentation
    sum = sum + i
print("sum 1..5 = {}\n", sum)

if sum > 10: print("big")       // single statement
else: print("small")

while sum > 0:
    sum = sum - 1
    print("sum = {}\n", sum)

each ch in "Zero":              // iterate over a string's characters
    print("char: {}\n", ch)

switch sum:
    case 0: print("zero\n")
    default: print("other\n")

try:                            // catch Rust panics
    call_rust("panic!(\"boom\");")
catch e:
    print("caught: {}\n", e)
```

## Self-hosting

The self-hosted LLVM-backend compiler lives in [`bootstrap/compiler.zero`](bootstrap/compiler.zero) —
byte-level lexer, indentation-aware parser, header loader, static checks and textual LLVM IR emitter
in a single file written in Zero. It covers the complete LLVM core language: top-level entry or
`func main()`, functions and optional type annotations (runtime-checked), `if`/`else_if`/`else`,
`while`, plain and fluent `for` ranges, `each`, `switch`, `break`/`continue`, floats, `type_to`,
`<const>` enforcement, `+<path>`, standard headers (`math`/`strings`/`sys`/`sleep`/`io`) and
relative `.zh` headers.

The Rust-hosted `zero` compiler builds stage 1; stage 1 compiles its own source into stage-2 IR,
clang builds stage 2, and stage 2 compiles the same source again. Stage-2 and stage-3 IR are
byte-identical (`stage2.ll == stage3.ll`), which is the classic bootstrap fixpoint. Rust-only
features (`try/catch`, streams, `call_rust`/lowlevel, `win`/`network`/`server`) stay on the Rust
backend and are reported as such by the self-hosted compiler.

- Runtime builtins for the bootstrap compiler: `import boot` (dynamic lists, string builders,
  file I/O, `argv`, UTF-8 helpers) mapped to `runtime.c`.
- Sample compiled by the self-hosted compiler: [`bootstrap/examples/hello.zero`](bootstrap/examples/hello.zero).
- Full guide, supported subset, commands, and roadmap: [`bootstrap/README.md`](bootstrap/README.md).
- Automated check: `cargo test -p zeroc-llvm --test selfhost`.

## Contributing

All contributions are welcome. Please follow these conventions.

**Code style**

- Zero code (`*.zero`, `*.zh`) uses **camelCase** for variable and function
  names (`greetUser`, `userName`). The compiler is *case-insensitive* about
  this: it simply passes identifiers through to the generated Rust code.
- Rust code (the compiler itself, `std/` headers) follows `rustfmt` and
  standard Rust conventions (`snake_case`).
- Keep changes small, focused, and covered by unit tests.

**Commit messages**

Use the conventional format:

```
<type>(<scope>): <subject>
```

Examples:

```
feat(parser): add string interpolation
fix(codegen): keep short-circuit in and/or
docs(readme): rewrite landing section
test(scope): cover const shadowing
refactor(import): split stdlib loader
```

- `<type>`: `feat`, `fix`, `docs`, `test`, `refactor`, `perf`, `chore`, ...
- `<scope>`: the module you touched (`lexer`, `parser`, `scope`, `import`,
  `codegen`, `io`, `readme`, ...).
- `<subject>`: imperative mood, lowercase, no trailing period.

**Before opening a PR**

- `cargo fmt` and `cargo test` must pass.
- Add or update unit tests for your change.
- Update `examples/` and this README when the language surface changes.

## Comparison with other languages

Zero is not trying to replace anything — it is a bridge between the ease of
dynamic languages and the power of Rust / LLVM.

| Aspect | Zero | C++ (clang) | Rust | Go | Python |
| --- | --- | --- | --- | --- | --- |
| Typing | dynamic, optional annotations | static, strong | static, strong | static, strong | dynamic |
| Execution | LLVM IR → native (Rust fallback) | compiled (LLVM) | compiled (LLVM) | compiled native + GC | interpreted |
| Memory | arena, no GC yet (Rust-safe lowlevel) | manual | ownership / borrowing | GC | GC |
| Low-level access | `call_rust` / `call_sys` / `scope lowlevel` | first-class | `unsafe` / FFI | cgo / asm | `ctypes` / `cffi` |
| Std library | `io` / `stream` / `math` / `network` / `server` / `win` (growing) | STL + ecosystem | std + crates | rich std | huge stdlib |
| Learning curve | low | high | high | low–medium | low |
| Best for | teaching, scripts, quick native tools | systems / performance | systems / safety | services / tooling | data / glue / general |

### Indicative benchmarks

Measured on Windows x64 (clang 23.1.7, rustc 1.100.1, Go 1.27.5, CPython 3.15.2),
best of 5 runs, including process startup. `fib(n)` / `sum(n)` read `n` from
stdin so compilers cannot constant-fold the result.

| Benchmark | Zero | C++ (clang -O2) | Rust (-O) | Go | Python |
| --- | --- | --- | --- | --- | --- |
| Hello: compile time | ~0.29 s | ~0.17 s | ~0.23 s | ~0.16 s | ~0.21 s (pyc) |
| Hello: artifact size | ~164 KB | ~112 KB | ~128 KB | ~2.4 MB | 151 B pyc (+ interpreter) |
| `sum(10_000_000)` | ~45 ms | ~133 ms | ~42 ms | ~46 ms | ~705 ms |
| `fib(30)` | ~40 ms | ~42 ms | ~43 ms | ~48 ms | ~246 ms |

Zero is dynamically typed, but its LLVM backend emits guarded fast paths for
integer-heavy code: eligible `for` loops and pure integer functions are unboxed
into raw `i64` values and fall back to the boxed `ZVal` runtime whenever a value
is not an Int. Combined with the arena allocator, small-int cache and LTO in
`-o2`/`-o3`, that puts Zero on par with the native languages above on these
microbenchmarks.

Design trade-offs:

- Zero gives up Rust's static type safety for simplicity, but keeps an
  escape hatch: any function can `call_rust(...)` or open a `lowlevel`
  scope and drop down to real Rust, with full access to native performance
  and memory-safety guarantees.
- It is not a general-purpose language yet. It exists to explore a
  *low-level framework* for a language: scopes, headers, dynamic values,
  and a tiny standard library — enough to grow into something bigger.

## Build & usage

```bash
cargo build --release              # build the `zero` compiler
cargo run -- examples\hello.zero   # build a native executable (default -o2)
cargo run -- examples\hello.zero -llvm -o hello.ll   # LLVM IR only
cargo run -- examples\hello.zero -rust -o hello.rs   # Rust source only
cargo run -- examples\hello.zero -wasm -o hello.wasm # WebAssembly
cargo run -- examples\hello.zero -o3   # full optimization (LTO)
```

- `zero <input.zero>` — default: compile and build a native executable for
  the current platform with the **LLVM backend** (primary compiler): emits
  LLVM IR (`<stem>.ll`) and compiles it with `clang` together with an
  embedded C runtime (`crates/zeroc-llvm/src/runtime.c`). **Backend
  routing:** the Rust compiler (`rustc`, or Cargo for `win`/`network`) is
  used only for programs that need `try`/`catch`, io streams
  (`set_stream` / `streaming` / `stop_streaming`), `call_rust` / `scope
  lowlevel`, or `win` / `network` / `server`; the chosen backend is printed
  (`note: using Rust backend (try/catch)`). Set `ZERO_CLANG` to choose a
  specific clang binary.
- Optimization levels (default `-o2`):
  - `-o1` no optimization (fastest build);
  - `-o2` high value optimization (`opt-level=2` + strip / release + thin
    LTO for `win`);
  - `-o3` full optimization (`opt-level=3` + `lto=fat` + single codegen
    unit).
- `zero <input.zero> -llvm [-o out.ll]` — only generate LLVM IR
  (stdout if no `-o`); errors for programs that need the Rust backend.
- `zero <input.zero> -rust [-o out.rs]` — only generate Rust source
  (stdout if no `-o`) with the Rust backend.
- `zero <input.zero> --target <triple>` — cross-compile for another platform
  (default: host). Examples:
  - `--target x86_64-unknown-linux-musl` — static Linux x86_64 ELF (install
    the Rust target first: `rustup target add x86_64-unknown-linux-musl`);
  - `--target wasm32-unknown-unknown` — same as `-wasm`.
  The LLVM backend passes `--target=<triple>` to `clang` (set `ZERO_SYSROOT`
  to a cross C sysroot); when no cross sysroot is available it falls back to
  the Rust backend (`rustc --target <triple>` with the bundled `rust-lld`).
- `zero <input.zero> -wasm [-o out.wasm]` — generate Rust, compile it to
  WebAssembly, and emit an `<out>.js` runtime glue (`rustup target add
  wasm32-unknown-unknown` may be needed). The glue bridges `print` to the
  host console and `net.*` HTTP to `fetch`/XHR, so `network` programs work
  in wasm too. Run with `node out.js` or load `out.wasm` in a browser.
- **Language / i18n**: output follows the operating-system locale by default
  (`en` and `zh-CN` are built in). Use `--lang <locale>` for a one-run override,
  `ZERO_LANG=<locale>` as an environment override, or
  `zero --set-lang <locale|system>` to persist the choice in the user settings
  file (`%APPDATA%\Zero\settings.toml` on Windows,
  `$XDG_CONFIG_HOME/zero/settings.toml` or `~/.config/zero/settings.toml` on
  Linux, `~/Library/Application Support/Zero/settings.toml` on macOS).
  Compiler diagnostics, generated-program runtime errors, and `parrot` share
  the same setting. Precedence: `--lang` > `ZERO_LANG` > settings > system > `en`.
- **Stability limits**: source files are capped at 4 MiB, token streams at
  100,000 tokens, expression nesting at 24 / 128 nodes, statement nesting at 32,
  `else_if` chains at 64, and imports at depth 32 / 128 files / 16 MiB total.
  Pathological input is rejected with a normal diagnostic instead of panicking
  or exhausting the stack.
- `zero <input.zero> -errors` — static error scan only (no build): parses
  and checks the whole program, collects every syntax and semantic error,
  and prints them as a TOML-style list (`errors = ["e1", "e2"]`, then a
  `[error.e1]` section with `e1.error` and `e1.scope = [1.1, 1.5]`).
  `scope` is `line.column` pairs: the integer part is the 1-based line,
  the fractional part the column (1-based character offset on that line).
  Exit code 0 when clean, 1 otherwise.
- `parrot <command>` — the standalone package manager for third-party
  libraries. `parrot install <source> [name]` installs into `third_party/`
  (found by walking up from the current directory, or `ZERO_THIRD_PARTY`);
  `source` may be a git URL/repo (cloned) or a local file/directory
  (copied). Also `parrot uninstall <name>`, `parrot list`, and
  `parrot update [name]` (git pull). Compiling `import <lib>` then resolves
  the library from `third_party/`. parrot is a cockatiel serving the
  cat: all of its messages chirp (`✓ 啾～ 玄凤鹦鹉为主人的猫装好了 <name>
  (´｡• ᵕ •｡`)`).
- `zero <input.zero> fmt [-o out.zero]` — format the source into canonical
  form (4-space indent, `{ ... }` function bodies, Python-style control
  blocks, precedence-safe parentheses, `+=`/`-=`/`*=` restored). Writes to
  stdout, or to `-o <output>`. `//` comments are not preserved by the
  formatter.
- Performance: the LLVM C runtime object is compiled once and cached in
  `%TEMP%/zero-llvm-cache/` (reused across builds); the C runtime uses a
  bump arena allocator and caches small integers (-128..1023), booleans and
  nil.
- If the default linker is missing (e.g. no MSVC `link.exe`), it retries
  with the bundled `rust-lld`.
- Windows note: this repo's `.cargo/config.toml` uses Rust's bundled
  `rust-lld` linker so the project builds even without MSVC `link.exe`.

## Project layout

```text
src/                 zero CLI (root package `zeroc`)
  main.rs            thin entry: parse args and dispatch to a mode
  cli.rs             argument parsing + usage text
  build.rs           build orchestration (LLVM/clang default, Rust fallback)
  commands.rs        `-errors` static scan + `fmt` formatter
crates/              workspace of library crates
  zeroc-diag/        diagnostics (span, error rendering)
  zeroc-lexer/       tokenizer (token, raw lowlevel block scanner)
  zeroc-ast/         syntax tree (expr, stmt)
  zeroc-parser/      recursive-descent parser
  zeroc-scope/       scope analysis + function/type checks
  zeroc-import/      header loading (stdlib, loader)
  zeroc-driver/      shared pipeline: analyze / check / emit Rust / emit LLVM
  zeroc-codegen/     Rust backend (Rust source + runtime)
  zeroc-llvm/        LLVM backend (LLVM IR emitter + C runtime)
  zeroc-fmt/         pretty-printer / source formatter
  parrot/            standalone package manager (install/list/update)
std/
  stream.rs          low-level stream abstraction (shell / file)
  stream_io.rs       IO stream wrapper
  io.rs              user-facing io: print / input_s / input / set_stream
  lowlevel_math.rs   low-level math: basic arithmetic in raw Rust
  math.zh            math library in Zero: advanced functions on lowlevel_math
  lowlevel_strings.rs low-level string ops in raw Rust
  strings.zh         string library in Zero: advanced functions on lowlevel_strings
  lowlevel_sys.rs    low-level OS interaction in raw Rust (path join/kill)
  sys.zh             sys library in Zero: +<path> operator, formatPath, taskkill
  lowlevel_win.rs    low-level window backend (Slint + Material Design, Rust)
  lowlevel_sleep.rs  low-level sleep in raw Rust
  sleep.zh           sleep library in Zero: sleep(ms)
  network_stream.rs  low-level networking: raw TCP + HTTP/HTTPS (ureq/rustls)
  network.zh         network library in Zero: connect / send / recv / close
  lowlevel_server.rs  low-level Flask-style HTTP server in raw Rust (std::net)
examples/            runnable examples (hello_zero, func_typed, control_demo, ...)
bootstrap/           self-hosting milestone
  compiler.zero      bootstrap compiler subset written in Zero
  examples/          hello.zero + tour.zero compiled by the self-hosted compiler
  README.md          bootstrapping guide, supported subset, roadmap
```

## Roadmap

- Self-hosting: add Rust-backend output for Rust-only features (`try/catch`, streams,
  `call_rust`/lowlevel, `win`/`network`/`server`), the built-in `clang`/`rustc` driver and CLI
  modes (`-o1..-o3`, `--target`, `-rust`, `-wasm`, `-errors`, `fmt`), full diagnostics, and the
  integer fast paths, then replace the Rust host for normal LLVM builds.
- A module system, incremental compilation, and editor tooling. Nothing here is
  scheduled — it is a list of ideas, and contributions are welcome.

## License

[Mozilla Public License 2.0](LICENSE) (MPL-2.0).
