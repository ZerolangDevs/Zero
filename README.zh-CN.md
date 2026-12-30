# Zero

[English](README.md) | [中文](README.zh-CN.md)

一门为需要轻松快速编程的人打造的现代编程语言
(A modern programming language for people who need to program easily and quickly)

> **⚠️ 警告 —— 项目处于极其早期阶段**
>
> Zero 正处于非常早期的开发阶段。语言、编译器以及生成的代码**不稳定，不应被视为安全或可用于生产环境**。任何时候都可能发生破坏性变更，请勿将其用于任何重要的场景。

## Hello, Zero

```zero
// examples/hello_zero.zero
import io

func greetUser(name<string>): {
    print("Hello, {}!\n", name)
}

// 无需 main：顶层语句就是程序入口
version = "0.3"
greetUser("Zero")
print("Zero v{}\n", version)
print("1 + 2 * 3 = {}\n", 1 + 2 * 3)
```

```bash
cargo run --release -- examples/hello_zero.zero
./hello_zero                   # Windows：hello_zero.exe
```

输出：

```
Hello, Zero!
Zero v0.3
1 + 2 * 3 = 7
```

## 这是什么

Zero 是一门小型、动态、**默认无类型**的语言：默认降为 LLVM IR 并用 `clang` 编译为原生可执行文件；用到 Rust 专有特性的程序会回落到生成 Rust 源码、再交给 `rustc`。它是一个"编程语言的底层框架"：大部分时候你能享受脚本语言的轻松，而在需要时又能随时下潜到原生 Rust 或操作系统层面。

- **无需 `main` 函数** —— 顶层语句就是程序入口（Python 风格脚本）。
- **动态变量** —— `name = value` 创建或覆盖变量，无需类型标注（`name = value<const>` 声明为不可变）。赋值会**更新最近存在的绑定**（跨作用域，因此循环可以累加），只有不存在时才创建新变量。
- **列表与排序** —— `list xs` 提前创建空列表；`xs[i] = value` 写入时自动扩展，嵌套 `xs[i][j] = value` 自动创建缺失的子列表，越界读取返回 `NULL`，`xs[i] += n` / `-=` / `*=` 原地更新。`sort(xs)` 使用原地稳定 **Timsort**，`listLen(xs)` 与 `listPop(xs)` 是核心辅助函数。列表是共享句柄，传入函数后可修改调用方的列表。
- **作用域机制** —— 默认处于 `highlevel` 作用域；支持显式的 `scope highlevel { ... }` / `scope lowlevel { ... }` 块，以及通过 `call_rust` 直接写原生 Rust。
- **三个内置底层钩子**：
  - `call_rust("...")` —— 在低层作用域内联一段原生 Rust 代码
  - `call_sys("命令")` —— 调用系统命令（shell / 文件流感知）
  - `import 头文件` —— 导入 `.zh`（递归编译）或 `.rs`（原样内联）头文件；第三方库从 `third_party/` 目录解析
- **运算符与表达式** —— 算术（支持 `int` 与 `float`）、比较、逻辑 `and` / `or`（短路求值）、一元 `-` / `!`、括号、布尔字面量，以及 `NULL` 值。
- **类型与转换** —— 参数和返回值可以标注类型（`int` / `float` / `string` / `bool`），也可以保持动态；`type_to<int>(x)` 可显式转换任意值（同样支持 `type_to<float>`、`type_to<string>`、`type_to<bool>`）。
- **`func` 关键字** —— `func add(a<int>, b<int>) -> int: a + b`。
- **复合赋值** —— `+=` / `-=` / `*=` 更新已存在的变量。
- **标准库 `io`** —— `print`、`input_s`、`input`、`set_stream`，以及 `streaming(from, to)` / `stop_streaming(from, to)` 用于后台桥接两条流（`"shell"`、`"net"` 或文件路径）。构建在 `io -> stream_io -> stream` 依赖链之上（shell / 文件 / 网络流）。
- **标准库 `math`** —— 包含两个头文件：`lowlevel_math`（原生 Rust，基本运算
  `zadd` / `zsub` / `zmul` / `zdiv` / `zrem` / `zneg`）和 `math`（用 Zero 编写，
  构建于 `lowlevel_math` 之上）提供高级函数：`abs`、`sign`、`max`、`min`、
  `clamp`、`pow`、`factorial`、`gcd`、`lcm`、`is_even`、`is_odd`、`digit_sum`，以及浮点辅助函数 `sqrt` / `floor` / `ceil` / `round`。
- **标准库 `strings`** —— 包含两个头文件：`lowlevel_strings`（原生 Rust：`zlen` / `zupper` / `zlower` / `ztrim` / `zcontains` / ……）和 `strings`（用 Zero 编写）提供 `len`、`upper`、`lower`、`trim`、`contains`、`startswith`、`endswith`、`char_at`、`substr`、`replace`、`repeat`、`reverse`、`index_of`、`count`、`is_empty`，以及 `capitalize`、`count_words`、`is_palindrome`、`truncate`、`remove_spaces`。
- **标准库 `sys`** —— 操作系统交互（`import sys`）：`path1 +<path> path2` 路径拼接运算符、`userPath()`（用户根目录）、`formatPath(path)` 路径规范化、`taskkill(target)` 结束进程（按映像名或 PID），构建于 `sys -> lowlevel_sys` 之上。
- **标准库 `network`** —— 网络（`import network`），全部通过 `net.*` 命名空间：裸 TCP `net.connect(host, port)` / `net.send(data)` / `net.recv()` / `net.close()`，以及跨平台 HTTP 客户端（支持 `http://` 与 `https://`，TLS 基于 rustls / `ureq`）：`net.get(url)`、`net.post(url, data)`、`net.put(url, data)`、`net.delete(url)`、`net.download(url, file)`、通用 `net.httpRequest(method, url, data)`。构建于 `network -> network_stream -> stream` 之上，可与 `io.streaming` 配合管道数据。使用 `network` 的程序会作为带 `ureq` 依赖的 Cargo 工程来编译（Windows / Linux / macOS 通用）。
- **标准库 `server`** —— HTTP 服务器（`import server`），net.* 风格：用 `server.get/post/put/delete(path, handler)` 或通用 `server.request(method, path, handler)` 注册路由，`server.start(port)` 阻塞启动。路径参数用 `{name}`（与 print 格式一致）：`/user/{id}`。handler 可不带参数或带 `(method, path, body)`；handler 内可用 `server.query(key)`、`server.header(name)`、`server.param(key)` 访问当前请求。构建于 `server -> lowlevel_server`，是纯 `std::net` 的 HTTP/1.1 服务器（每连接一线程）。
- **窗口库 `win`** —— 原生 GUI（`import win`，跨平台）：基于 **Slint** 并使用 **Material Design** 样式。用 `name<win> = { x=..., y=..., size=... }` 新建窗口，`win.update()` 驱动窗口，控件管理用 `win.add.button/text/input/select/selects/switch/slider/checkbox/spinbox/textedit/progress/group(...)`（命名参数 `x` / `y` / `size` / `id` / `items` / `onclick`，输入框还有 `into=(var)`）以及 `win.<id>.del()` / `win.<id>.update(...)`。`zeroc --build` 会把这类程序作为带 Slint 的 Cargo 工程来编译。
- **控制流（`import control`）** —— `if` / `else_if` / `else`、`while`、`for x in a..b`、`each x in ...`、`switch`、`try` / `catch`，以及循环内的 `break` / `continue`。范围也可以写成流式 `for i in from(x).to(y).step(s)` —— 调用顺序任意，`from` 默认 0、`step` 默认 1，顾头不顾尾。控制体以 `:` 引导，支持 `{ ... }` 块、单语句、或**不用花括号的缩进块**。
- **标准库 `sleep`** —— `import sleep` 提供 `sleep(ms)`，按毫秒暂停。

## 控制流

```zero
// examples/control_demo.zero
import io
import control

sum = 0
for i in 1..5:                  // Python 风格：冒号 + 缩进
    sum = sum + i
print("sum 1..5 = {}\n", sum)

if sum > 10: print("big")       // 单语句
else: print("small")

while sum > 0:
    sum = sum - 1
    print("sum = {}\n", sum)

each ch in "Zero":              // 遍历字符串字符
    print("char: {}\n", ch)

switch sum:
    case 0: print("zero\n")
    default: print("other\n")

try:                            // 捕获 Rust panic
    call_rust("panic!(\"boom\");")
catch e:
    print("caught: {}\n", e)
```

## 自举

自举的 LLVM 后端编译器位于 [`bootstrap/compiler.zero`](bootstrap/compiler.zero)：单文件内用 Zero 实现字节级词法、
缩进敏感语法、头文件加载、静态检查与文本 LLVM IR 发射，覆盖完整的 LLVM 核心语言——顶层入口或
`func main()`、函数与可选类型标注（运行时校验）、`if`/`else_if`/`else`、`while`、普通与流式 `for` 范围、
`each`、`switch`、`break`/`continue`、浮点数、`type_to`、`<const>` 约束、`+<path>` 路径拼接、标准头文件
（`math`/`strings`/`sys`/`sleep`/`io`）与相对 `.zh` 头文件。

Rust 实现的 `zero` 编译器先构建出 stage 1；stage 1 编译自身源码得到 stage-2 IR，再由 `clang` 编译出
stage 2；stage 2 再编译同一份源码，得到的 stage-3 IR 与 stage-2 逐字节一致（`stage2.ll == stage3.ll`），
即经典的自举不动点。`try/catch`、io 流、`call_rust`/lowlevel、`win`/`network`/`server` 仍由 Rust 后端负责，
自举编译器会对它们明确提示需要 Rust 后端。

- 自举运行时内建：`import boot`（动态列表、字符串构建器、文件 I/O、`argv`、UTF-8 辅助），由 `runtime.c` 实现。
- 自举编译器编译的示例：[`bootstrap/examples/hello.zero`](bootstrap/examples/hello.zero)。
- 完整说明、当前支持子集、运行命令与路线图：[`bootstrap/README.md`](bootstrap/README.md)。
- 自动验证：`cargo test -p zeroc-llvm --test selfhost`。

## 贡献规范

欢迎一切贡献，请遵守以下约定。

**代码风格**

- Zero 代码（`*.zero`、`*.zh`）的变量名和函数名使用 **camelCase**（例如 `greetUser`、`userName`）。编译器对此大小写不敏感：它只是把标识符原样透传给生成的 Rust 代码。
- Rust 代码（编译器本身、`std/` 头文件）遵循 `rustfmt` 与标准 Rust 惯例（`snake_case`）。
- 保持改动小而聚焦，并为改动补充单元测试。

**提交信息**

请使用常规提交格式：

```
<type>(<scope>): <subject>
```

示例：

```
feat(parser): add string interpolation
fix(codegen): keep short-circuit in and/or
docs(readme): rewrite landing section
test(scope): cover const shadowing
refactor(import): split stdlib loader
```

- `<type>`：`feat`（新功能）、`fix`（修复）、`docs`（文档）、`test`（测试）、`refactor`（重构）、`perf`（性能）、`chore`（杂务）……
- `<scope>`：你所改动的模块（`lexer`、`parser`、`scope`、`import`、`codegen`、`io`、`readme`……）。
- `<subject>`：祈使句、小写、结尾不加句号。

**发起 PR 之前**

- `cargo fmt` 与 `cargo test` 必须通过。
- 为你的改动添加或更新单元测试。
- 当语言表层发生变更时，同步更新 `examples/` 与本 README。

## 与其他语言的对比

Zero 无意取代任何语言，它是一座桥梁：连接动态语言的轻松与 Rust / LLVM 的强大。

| 方面 | Zero | C++ (clang) | Rust | Go | Python |
| --- | --- | --- | --- | --- | --- |
| 类型系统 | 动态，可选类型标注 | 静态强类型 | 静态强类型 | 静态强类型 | 动态 |
| 执行方式 | LLVM IR → 原生（Rust 兜底）| 编译为原生（LLVM）| 编译为原生（LLVM）| 编译为原生 + GC | 解释执行 |
| 内存管理 | arena，暂未 GC（lowlevel 可下潜 Rust）| 手动管理 | 所有权 / 借用 | GC | GC |
| 底层访问 | `call_rust` / `call_sys` / `scope lowlevel` | 一等公民 | `unsafe` / FFI | cgo / 汇编 | `ctypes` / `cffi` |
| 标准库 | `io` / `stream` / `math` / `network` / `server` / `win`（成长中）| STL + 生态 | std + crates | 丰富标准库 | 庞大标准库 |
| 学习曲线 | 低 | 高 | 高 | 低–中 | 低 |
| 最适合 | 教学、脚本、快速原生工具 | 系统 / 性能 | 系统 / 安全 | 服务 / 工具 | 数据 / 胶水 / 通用 |

### 实测基准（仅供参考）

环境：Windows x64（clang 23.1.7、rustc 1.100.1、Go 1.27.5、CPython 3.15.2），取 5 次运行中的最好成绩，含进程启动时间。`fib(n)` / `sum(n)` 从 stdin 读入 `n`，避免编译器常量折叠。

| 基准 | Zero | C++ (clang -O2) | Rust (-O) | Go | Python |
| --- | --- | --- | --- | --- | --- |
| Hello 编译耗时 | ~0.29 s | ~0.17 s | ~0.23 s | ~0.16 s | ~0.21 s（pyc）|
| Hello 产物大小 | ~164 KB | ~112 KB | ~128 KB | ~2.4 MB | 151 B pyc（+解释器）|
| `sum(10_000_000)` | ~45 ms | ~133 ms | ~42 ms | ~46 ms | ~705 ms |
| `fib(30)` | ~40 ms | ~42 ms | ~43 ms | ~48 ms | ~246 ms |

Zero 是动态类型语言，但 LLVM 后端会为整数热点生成带守卫的快速路径：把满足条件的 `for` 循环和纯整数函数拆箱为原生 `i64`，遇到非 Int 值时自动回落到 boxed `ZVal` 运行时。配合 arena 分配器、小整数缓存以及 `-o2`/`-o3` 下的 LTO，上述微基准已与原生静态编译语言处于同一水平。

设计取舍：

- Zero 以简单性换取了 Rust 的静态类型安全，但保留了逃生通道：任何函数都可以调用 `call_rust(...)` 或打开 `lowlevel` 作用域，下潜到真正的 Rust，完整使用原生的性能与内存安全保证。
- 它目前还不是一门通用语言。它的存在是为了探索"语言的底层框架"：作用域、头文件、动态值，以及一个足够小的标准库——足以成长为一个更大的东西。

## 构建与使用

```bash
cargo build --release              # 构建 zero 编译器
cargo run -- examples\hello.zero   # 默认：构建原生可执行文件（-o2）
cargo run -- examples\hello.zero -llvm -o hello.ll   # 只生成 LLVM IR
cargo run -- examples\hello.zero -rust -o hello.rs   # 只生成 Rust
cargo run -- examples\hello.zero -wasm -o hello.wasm # WebAssembly
cargo run -- examples\hello.zero -o3   # 完全优化（LTO）
```

- `zero <input.zero>` —— 默认：用 **LLVM 后端**（主编译器）编译并构建当前平台的原生可执行文件：生成 LLVM IR（`<stem>.ll`），再交给 `clang` 与内嵌的 C 运行时（`crates/zeroc-llvm/src/runtime.c`）一起编译链接。**后端分工**：只有用到 `try`/`catch`、io 流（`set_stream` / `streaming` / `stop_streaming`）、`call_rust` / `scope lowlevel`，或 `win` / `network` / `server` 的程序才交给 Rust 编译器（`rustc`；`win`/`network` 用 Cargo 工程），并会打印所选后端（如 `note: using Rust backend (try/catch)`）。可用 `ZERO_CLANG` 环境变量指定 clang。
- 优化档位（默认 `-o2`）：`-o1` 无优化（构建最快）；`-o2` 高性价比（`opt-level=2` + strip / win 用 release + thin LTO）；`-o3` 完全优化（`opt-level=3` + `lto=fat` + 单 codegen 单元）。
- `zero <input.zero> -llvm [-o out.ll]` —— 只生成 LLVM IR（无 `-o` 时输出到标准输出）；需要 Rust 后端的程序会直接报错。
- `zero <input.zero> -rust [-o out.rs]` —— 用 Rust 后端只生成 Rust 源码（无 `-o` 时输出到标准输出）。
- `zero <input.zero> --target <triple>` —— 交叉编译到其他平台（默认本机）。示例：`--target x86_64-unknown-linux-musl`（静态 Linux x86_64 ELF，需先 `rustup target add x86_64-unknown-linux-musl`）；`--target wasm32-unknown-unknown`（等价于 `-wasm`）。LLVM 后端会把 `--target=<triple>` 传给 `clang`（交叉 C sysroot 用 `ZERO_SYSROOT` 指定）；没有交叉 sysroot 时自动回落到 Rust 后端（`rustc --target <triple>` + 自带 `rust-lld`）。
- `zero <input.zero> -wasm [-o out.wasm]` —— 生成 Rust、编译为 WebAssembly，并输出 `<out>.js` 运行时胶水（可能需要 `rustup target add wasm32-unknown-unknown`）。胶水把 `print` 桥接到宿主控制台、把 `net.*` HTTP 桥接到 fetch/XHR，因此 wasm 也支持 `network` 程序。运行方式：`node out.js` 或在浏览器中加载 `out.wasm`。
- **多语言 i18n**：默认跟随操作系统区域设置（内置 `en` 与 `zh-CN`）。可用 `--lang <locale>` 临时覆盖本次输出、用 `ZERO_LANG=<locale>` 通过环境变量覆盖，或用 `zero --set-lang <locale|system>` 持久化到用户设置文件（Windows：`%APPDATA%\Zero\settings.toml`；Linux：`$XDG_CONFIG_HOME/zero/settings.toml` 或 `~/.config/zero/settings.toml`；macOS：`~/Library/Application Support/Zero/settings.toml`）。编译器诊断、生成程序的运行时错误和 `parrot` 共享同一设置。优先级：`--lang` > `ZERO_LANG` > 设置文件 > 系统区域 > `en`。
- **稳定性限制**：源文件最大 4 MiB，token 流最多 100,000 个，表达式嵌套最多 24 层 / 128 个节点，语句嵌套最多 32 层，`else_if` 链最多 64 个，头文件导入最多 32 层 / 128 个 / 总计 16 MiB。猎奇或恶意输入会得到正常诊断，而不是 panic 或栈溢出。
- `zero <input.zero> -errors` —— 静态错误扫描（不构建）：解析并检查整个程序，收集所有语法与语义错误，输出 TOML 风格错误列表（`errors = ["e1", "e2"]`，随后是 `[error.e1]` 段，含 `e1.error` 与 `e1.scope = [1.1, 1.5]`）。`scope` 为 `行.列` 对：整数部分为 1 起始的行号，小数部分为该行内的 1 起始列号（第几个字符）。无错误退出码 0，有错误退出码 1。
- `parrot <command>` —— 独立的第三方库包管理器。`parrot install <source> [name]` 安装到 `third_party/`（从当前目录向上查找，或 `ZERO_THIRD_PARTY` 环境变量指定）；`source` 可以是 git URL / 仓库（克隆）或本地文件 / 目录（拷贝）。另有 `parrot uninstall <name>`、`parrot list`、`parrot update [name]`（git pull）。编译时 `import <lib>` 会从 `third_party/` 解析库。parrot 是一只为主人的猫效劳的玄凤鹦鹉，所有提示都用啾啾声（`✓ 啾～ 玄凤鹦鹉为主人的猫装好了 <name> (´｡• ᵕ •｡`)`）。
- `zero <input.zero> fmt [-o out.zero]` —— 把源码格式化为规范形式（4 空格缩进、函数体 `{ ... }`、Python 风格控制流块、按优先级补括号、`+=`/`-=`/`*=` 还原）。输出到标准输出，或用 `-o <output>` 写文件。格式化器不保留 `//` 注释。
- 性能：LLVM 的 C 运行时会编译一次并缓存在临时目录 `zero-llvm-cache/`，后续构建直接复用；运行时使用 arena 分配器，并缓存小整数（-128..1023）、布尔与 nil 单例。
- 如果默认链接器缺失（例如没有 MSVC `link.exe`），会自动改用 Rust 工具链自带的 `rust-lld` 链接器重试。
- Windows 说明：本仓库的 `.cargo/config.toml` 使用 Rust 自带的 `rust-lld` 链接器，因此即使没有 MSVC `link.exe` 也能构建。

## 项目结构

```text
src/                 zero 命令行（根包 zeroc）
  main.rs            薄入口：解析参数后按模式分发
  cli.rs             参数解析 + 用法文本
  build.rs           构建编排（默认 LLVM/clang，Rust 兜底）
  commands.rs        `-errors` 静态扫描 + `fmt` 格式化
crates/              workspace 库 crate
  zeroc-diag/        诊断（源码区间、错误渲染）
  zeroc-lexer/       词法分析（token、lowlevel 原始块扫描）
  zeroc-ast/         语法树（表达式、语句）
  zeroc-parser/      递归下降解析器
  zeroc-scope/       作用域分析 + 函数 / 类型检查
  zeroc-import/      头文件加载（标准库、加载器）
  zeroc-driver/      统一编译管线：分析 / 检查 / 生成 Rust / 生成 LLVM
  zeroc-codegen/     Rust 后端（Rust 源码 + 运行时）
  zeroc-llvm/        LLVM 后端（LLVM IR 发射器 + C 运行时）
  zeroc-fmt/         源码格式化（pretty-printer）
  parrot/            独立包管理器（install / list / update，猫风格提示）
std/
  stream.rs          底层流抽象（shell / 文件）
  stream_io.rs       IO 流封装
  io.rs              面向用户的 io：print / input_s / input / set_stream
  lowlevel_math.rs   底层数学：原生 Rust 基本运算
  math.zh            数学库（Zero 实现）：基于 lowlevel_math 的高级函数
  lowlevel_strings.rs 底层字符串操作：原生 Rust
  strings.zh         字符串库（Zero 实现）：基于 lowlevel_strings 的高级函数
  lowlevel_sys.rs    底层系统交互：原生 Rust（路径拼接/结束进程）
  sys.zh             系统库（Zero 实现）：+<path> 运算符、formatPath、taskkill
  lowlevel_win.rs    底层窗口后端（Slint + Material Design，Rust）
  lowlevel_sleep.rs  底层睡眠：原生 Rust
  sleep.zh           睡眠库（Zero 实现）：sleep(ms)
  network_stream.rs  底层网络：TCP + HTTP/HTTPS（ureq + rustls）
  network.zh         网络库（Zero 实现）：connect / send / recv / close
  lowlevel_server.rs  底层 Zero 风格 HTTP 服务器（纯 std::net）
examples/            可运行示例（hello_zero、func_typed、control_demo……）
bootstrap/           自举里程碑
  compiler.zero      用 Zero 编写的自举编译器子集
  examples/          由自举编译器编译的 hello.zero + tour.zero
  README.md          自举指南、支持子集、路线图
```

## 路线图

- 自举：为 Rust 专属特性（`try/catch`、io 流、`call_rust`/lowlevel、`win`/`network`/`server`）补齐 Rust 后端代码生成，
  加入内置 `clang`/`rustc` 驱动与 CLI 模式（`-o1..-o3`、`--target`、`-rust`、`-wasm`、`-errors`、`fmt`）、完整诊断
  与整数快速路径，随后在正常 LLVM 构建中替换 Rust 宿主编译器。
- 模块系统、增量编译、编辑器工具链。以上都还没有排期——它们只是一些想法清单，欢迎贡献。

## 许可证

[Mozilla Public License 2.0](LICENSE)（MPL-2.0）。
